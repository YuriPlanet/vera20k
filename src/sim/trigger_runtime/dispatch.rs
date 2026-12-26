//! Tag event dispatch and Trigger polling: House, team, object and cell Tag
//! raises, Tag6E53A0 dispatch, Spring7265C0, Scenario variables and
//! Logic55AFB0's `advance_triggers` poll.

#[cfg(any(test, feature = "dev-overlays"))]
use super::TriggerTraceEvent;
use super::{
    EVENT_ANY, EVENT_ATTACKED, EVENT_BRIDGE_COLLAPSED, MAX_TRIGGER_SPRING_ACTIONS,
    MAX_TRIGGER_SPRING_DEPTH, SCENARIO_GLOBAL_COUNT, TagAttachment, TagEventInput, TagNote,
    TeamTagOrder, TriggerActionContext, TriggerEffect, TriggerRuntime, resolve_trigger_house,
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_bridge_offers;
use crate::sim::ext_modules::raise_module_global_stock_event;
use crate::sim::ext_modules::raise_module_line_events;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::events::register_live_trigger_event;
#[cfg(any(test, feature = "dev-overlays"))]
use crate::sim::trigger_runtime::trace::trace_spring;
use crate::sim::world::CallFollowUps;
use crate::sim::world::map_size_diamond;
use crate::sim::world::{FrameEffects, Simulation};

#[derive(Clone, Debug)]
pub(super) enum MovieContinuation {
    Spring(SpringCursor),
    Force { target: usize, ordinal: usize },
    Tag(TagCursor),
    Poll,
}

#[derive(Clone, Debug)]
pub(super) struct SpringCursor {
    index: usize,
    type_index: usize,
    input: TagEventInput,
    ordinal: usize,
    result: bool,
    #[cfg(any(test, feature = "dev-overlays"))]
    record: Option<(usize, u32)>,
}

#[derive(Clone, Debug)]
pub(super) struct TagCursor {
    index: usize,
    input: TagEventInput,
    repeat: i32,
    position: usize,
    fired: bool,
    detach_attachment: bool,
    detach_all: bool,
    retire_trigger: Option<usize>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct MovieDispatch {
    pub(super) waiting: bool,
    // The Rust stack unwinds from the movie toward its callers. Keep the
    // same order so, for example, Force finishes its targets before Spring
    // advances to the next action in the caller's list.
    continuations: Vec<(usize, MovieContinuation)>,
    later_tags: std::collections::VecDeque<(usize, TagEventInput)>,
}

impl TriggerRuntime {
    fn defer_for_movie(&mut self, continuation: MovieContinuation) {
        self.movie
            .continuations
            .push((self.spring_depth, continuation));
    }
}

impl Simulation {
    /// HouseClass::Update's Tag raise (`0x004F8F87..0x004F8FBC`): every eighth
    /// frame (signed `Frame % 8`), Tag6E53A0 raises event 8 with no object and
    /// the zero Cell on each of the House's Tags (+3C), last to first. The
    /// count (+48) is read once and the list re-read for every slot.
    /// RESIDUAL: a raise that shrinks the list leaves slots native still reads
    /// (the stale pointer past the count); VERA skips them. No retail
    /// skirmish trigger reaches it: their event-8 Tags fire once.
    pub(crate) fn raise_house_tags(
        &mut self,
        house: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if (self.session.binary_frame() as i32) % 8 != 0 {
            return;
        }
        #[cfg(any(test, feature = "dev-overlays"))]
        let trace_house = |sim: &mut Self, end: bool| {
            let house = sim.house_display_name(house).to_owned();
            Self::trace_event(
                &mut sim.trigger_runtime,
                sim.session.binary_frame(),
                |seq, binary_frame, _| TriggerTraceEvent::HouseRaise {
                    seq,
                    binary_frame,
                    house,
                    end,
                },
            );
        };
        #[cfg(any(test, feature = "dev-overlays"))]
        trace_house(self, false);
        let count = self
            .trigger_runtime
            .house_tags
            .get(&house)
            .map_or(0, Vec::len);
        let mut effects = Vec::new();
        for slot in (0..count).rev() {
            let Some(&tag) = self
                .trigger_runtime
                .house_tags
                .get(&house)
                .and_then(|tags| tags.get(slot))
            else {
                continue;
            };
            self.dispatch_live_tag_event(
                tag,
                TagEventInput {
                    kind: EVENT_ANY,
                    ..Default::default()
                },
                &mut effects,
                rules,
                overlay_registry,
                frame_effects,
            );
        }
        #[cfg(any(test, feature = "dev-overlays"))]
        trace_house(self, true);
        self.publish_trigger_effects(effects);
    }

    /// Raise what a callee left ([`TagNote`]), as its direct call would.
    pub(crate) fn raise_tag_note(
        &mut self,
        note: TagNote,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        match note {
            TagNote::Object { subject, input } => {
                let context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                self.dispatch_object_tag_input(subject, input, context);
            }
            TagNote::Live { tag, input } => {
                let mut effects = Vec::new();
                self.dispatch_live_tag_event(
                    tag,
                    input,
                    &mut effects,
                    rules,
                    Some(rules.overlay_registry()),
                    frame_effects,
                );
                self.publish_trigger_effects(effects);
            }
            TagNote::HouseAttacked(house) => {
                self.raise_house_attacked_tags(
                    house,
                    rules,
                    Some(rules.overlay_registry()),
                    frame_effects,
                );
            }
            TagNote::AresSuper {
                owner,
                kind,
                source,
            } => self.raise_ares_owner_tags(owner, kind, source, rules, frame_effects),
        }
    }

    /// `HouseClass::NotifyUnderAttack @ 0x004F93E0`'s Tag raise
    /// (`0x004F95D4..0x004F95FD`), which ends every call after the radar/EVA
    /// arms, for any House: Tag6E53A0 raises event 6 ("attacked by any
    /// house") with no object, the zero Cell `0x00A8EF98` (static init
    /// `0x004F50A0`), unforced and with no source, on each of the House's Tags
    /// (+3C), first to last. Every slot re-reads the list (`0x004F95E3`) and
    /// the count (+48, `0x004F95F7`), so a raise that detaches its Tag shifts
    /// the next one into the slot just passed, which the walk skips, as
    /// natively. Besides event 6, the raise meets event 8 and every event
    /// whose predicate ignores the raised kind (`has_occurred`), so
    /// it also springs a House's condition Triggers (timers, counts) between
    /// the House's own event-8 raises. Its callers own the NotifyUnderAttack
    /// admission. No own RNG draw, timer write or detach:
    /// Register/Spring/actions own those.
    pub(crate) fn raise_house_attacked_tags(
        &mut self,
        house: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.raise_house_tags_forward(
            house,
            TagEventInput {
                kind: EVENT_ATTACKED,
                ..Default::default()
            },
            rules,
            overlay_registry,
            frame_effects,
        );
    }

    /// The first-to-last House Tag walk that rereads the list and its count
    /// for every slot: NotifyUnderAttack's above and the Ares superweapon
    /// raises (`RaiseOwnerTagEvent`, Ares.dll 10032020/100325D0).
    pub(super) fn raise_house_tags_forward(
        &mut self,
        house: crate::sim::intern::InternedId,
        input: TagEventInput,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut effects = Vec::new();
        let mut slot = 0;
        while let Some(&tag) = self
            .trigger_runtime
            .house_tags
            .get(&house)
            .and_then(|tags| tags.get(slot))
        {
            self.dispatch_live_tag_event(
                tag,
                input,
                &mut effects,
                rules,
                overlay_registry,
                frame_effects,
            );
            slot += 1;
        }
        self.publish_trigger_effects(effects);
    }

    /// Retail gamemd.exe: TeamClass::Recalc6EA49F..6EA4D2 walks the Logic Tag
    /// list (items 8B40CC, count 8B40D8) backwards; TeamClass::AI walks forwards and
    /// revisits the slot after a successful raise (6E9312). Both broadcast
    /// to Logic Tags only (game.exe 6B8C6F/6B7C6E: items 866164, count 866170),
    /// before destroying the empty leaving Team. No own RNG draws, timers
    /// or detach: ordinary Register/Reset/actions own those effects.
    ///
    /// A true one-shot raise destroys a Trigger, so its revisits end. Residual:
    /// Rust revisits a repeating Tag only when the raise shifted another Tag
    /// into the slot. Natively that revisit never ends while one of its
    /// Triggers keeps occurring, and it can first spring a sibling Trigger
    /// that Rust drops.
    ///
    /// Reports whether any action fired or the world applied follow-ups.
    /// Registering an event alone can update trigger state but cannot move
    /// a team member, change a cell or affect recruiting.
    pub fn raise_team_left_map_tags(
        &mut self,
        order: TeamTagOrder,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let mut fired = false;
        let mut ordinal = match order {
            TeamTagOrder::Forward => Some(0),
            TeamTagOrder::Reverse => self.trigger_runtime.logic_tags.len().checked_sub(1),
        };
        let mut effects = Vec::new();
        while let Some(slot) = ordinal {
            if let Some(&tag) = self.trigger_runtime.logic_tags.get(slot) {
                let repeating = self.trigger_runtime.tag(tag).is_some_and(|live| {
                    self.trigger_runtime.tables().tag_types[live.type_index].repeat == 2
                });
                let raised = self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind: 23,
                        ..Default::default()
                    },
                    &mut effects,
                    rules,
                    registry,
                    frame_effects,
                );
                fired |= raised;
                if raised && self.trigger_runtime.logic_tags.is_empty() {
                    break;
                }
                if raised
                    && order == TeamTagOrder::Forward
                    && (!repeating || self.trigger_runtime.logic_tags.get(slot) != Some(&tag))
                {
                    continue;
                }
            } else if order == TeamTagOrder::Forward {
                break;
            }
            // Reverse traversal retains its original count. Shrinking
            // callbacks can leave stale native slots; safe storage skips them.
            ordinal = match order {
                TeamTagOrder::Forward => slot.checked_add(1),
                TeamTagOrder::Reverse => slot.checked_sub(1),
            };
        }
        self.publish_trigger_effects(effects);
        // Wasm module triggers on event 23 (RFC 0001 appendix 4.1), after
        // the map's Tags and while the leaving Team still exists.
        raise_module_global_stock_event(
            &mut self.substrate.call_follow_ups,
            &self.houses,
            &self.trigger_runtime,
            23,
            None,
            super::StockInput::NONE,
        );
        let follow_ups = self.has_call_follow_ups();
        self.apply_call_follow_ups(rules, frame_effects);
        fired || follow_ups
    }

    /// Original Tag6E53A0 attached-object ingress. `subject` chooses the
    /// attachment; `actor` and `source` keep the caller's distinct objects.
    /// Discovery6F4A18, Infantry519725/51978B/519B53/519F44/51A025/51A26A/
    /// 51A51C use this same funnel.
    /// Returns whether the caller had a nonnull Tag, independently of whether
    /// an action fired. Pickup481A7F skips its Alive reread without a Tag.
    #[inline]
    pub(crate) fn dispatch_object_tag_event(
        &mut self,
        subject: u64,
        kind: i32,
        actor: Option<u64>,
        source: Option<u64>,
        context: crate::sim::world::UninitContext<'_>,
    ) -> bool {
        if self.trigger_runtime.object_tag(subject).is_none()
            && !self.trigger_runtime.has_any_module_listener()
        {
            return false;
        }
        self.dispatch_object_tag_input(
            subject,
            TagEventInput {
                kind,
                actor,
                source,
                ..Default::default()
            },
            context,
        )
    }

    pub(super) fn dispatch_object_tag_input(
        &mut self,
        subject: u64,
        input: TagEventInput,
        mut context: crate::sim::world::UninitContext<'_>,
    ) -> bool {
        let tag = self.trigger_runtime.object_tag(subject);
        if tag.is_none() && !self.trigger_runtime.has_any_module_listener() {
            return false;
        }
        if let Some(tag) = tag {
            let mut effects = Vec::new();
            self.dispatch_live_tag_event(
                tag,
                input,
                &mut effects,
                context.rules(),
                context.registry(),
                context.effects(),
            );
            self.publish_trigger_effects(effects);
        }
        // Wasm module triggers on the same raise, after the object's Tag
        // (RFC 0001 appendix 4.1): one flag check without them.
        if self.trigger_runtime.module_listens(input.kind) {
            let other = input
                .source
                .or(input.actor.filter(|actor| *actor != subject));
            let stock = super::StockInput {
                actor: input.actor,
                source: input.source,
                ares_source: input.ares_source,
            };
            if let Some(event) = ModuleEvent::stock_object(input.kind, subject, other, stock) {
                self.raise_module_event(context.rules(), context.effects(), event);
            }
        }
        tag.is_some()
    }

    /// FootAI4DA7B0..4DA80C, after high-flight sight and before Process.
    /// Every signed frame divisible by16 raises CellTag59 for a +54 high
    /// flyer, including stationary actors hostile to the local viewer.
    /// Original Unit/Infantry/Aircraft +1B8=41BEA0 and +1BC=5F6960 use
    /// physical Location, independently of the locomotor navigation head.
    /// Source: original retail gamemd instructions and actual class tables;
    /// shared query comparisons: spatial_oracle/object_get_cell and
    /// object_flight_height; caller/getter and live Tag histories:
    /// spatial_oracle/tag_lifecycle.py --periodic-cell-events.
    /// No own RNG, timer or detach operation. The raise is its last act:
    /// left for the world caller ([`TagNote::Live`]).
    #[cfg(test)]
    pub(crate) fn dispatch_airborne_cell_tag_event(
        &mut self,
        actor: u64,
        context: crate::sim::world::UninitContext<'_>,
    ) {
        dispatch_airborne_cell_tag_event(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            &self.trigger_runtime,
            self.session.binary_frame(),
            actor,
            context,
        )
    }
}

/// FootAI4DA7B0..4DA80C, after high-flight sight and before Process.
/// Every signed frame divisible by16 raises CellTag59 for a +54 high
/// flyer, including stationary actors hostile to the local viewer.
/// Original Unit/Infantry/Aircraft +1B8=41BEA0 and +1BC=5F6960 use
/// physical Location, independently of the locomotor navigation head.
/// Source: original retail gamemd instructions and actual class tables;
/// shared query comparisons: spatial_oracle/object_get_cell and
/// object_flight_height; caller/getter and live Tag histories:
/// spatial_oracle/tag_lifecycle.py --periodic-cell-events.
/// No own RNG, timer or detach operation. The raise is its last act:
/// left for the world caller ([`TagNote::Live`]).
pub(crate) fn dispatch_airborne_cell_tag_event(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    binary_frame: u32,
    actor: u64,
    context: crate::sim::world::UninitContext<'_>,
) {
    if binary_frame & 15 != 0 {
        return;
    }
    let (tag, cell) = {
        let Some((entity, status)) = entities.get_with_status(actor) else {
            return;
        };
        if !entity.category().is_foot() {
            return;
        }
        let Some(terrain) = resolved_terrain else {
            return;
        };
        let cells = NativeCellQuery::canonical(terrain);
        if !crate::sim::movement::air_movement::is_high_flying_in_query(
            entity,
            status,
            &cells,
            Some((context.rules(), interner)),
        ) {
            return;
        }
        let physical = || crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        //4DA7D2 tests the first Cell's Tag;4DA7F8 obtains the receiver
        //again after41BEA0 packs Location XY. Each5F6960 preserves both
        //Map565730 lookups and the canonical Dummy's retained fields.
        let first = crate::sim::movement::ground_pose::query_object_cell(&cells, physical());
        if !triggers.cell_tags.contains_key(&first) {
            return;
        }
        let cell = crate::sim::movement::coord_cell(physical());
        let second = crate::sim::movement::ground_pose::query_object_cell(&cells, physical());
        let Some(&tag) = triggers.cell_tags.get(&second) else {
            return;
        };
        (tag, cell)
    };
    call_follow_ups.tag(TagNote::Live {
        tag,
        input: TagEventInput {
            kind: 59,
            actor: Some(actor),
            cell,
            ..Default::default()
        },
    });
}

impl Simulation {
    /// Bridge575EE0's per-cell ingress: each visited CellClass whose +3C Tag
    /// is nonnull calls Tag6E53A0(31, null actor, Cell ABD480, unforced,
    /// null source). ABD480 is the zero Cell (startup5618B0). The raise is
    /// synchronous inside the collapse traversal; HasOccurred71E940 admits
    /// it through71EC9A/71F069 (raised31, clear A8ED6B) without latching.
    pub(crate) fn dispatch_bridge_cell_tag_event(
        &mut self,
        cell: crate::map::cell_index::NativeCellIdentity,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(&tag) = self.trigger_runtime.cell_tags.get(&cell) {
            let mut effects = Vec::new();
            self.dispatch_live_tag_event(
                tag,
                TagEventInput {
                    kind: EVENT_BRIDGE_COLLAPSED,
                    ..Default::default()
                },
                &mut effects,
                rules,
                overlay_registry,
                frame_effects,
            );
            self.publish_trigger_effects(effects);
        }
        // Wasm module triggers bound to this cell (event 31, RFC 0001
        // appendix 4.1), after the map's. The shared dummy has no cell.
        if !self.trigger_runtime.module_listens(EVENT_BRIDGE_COLLAPSED)
            || !matches!(cell, crate::map::cell_index::NativeCellIdentity::Real(_))
        {
            return;
        }
        let Some(coord) = self
            .map
            .resolved_terrain
            .as_ref()
            .map(|terrain| terrain.native_cell_coord(cell))
        else {
            return;
        };
        let (Ok(x), Ok(y)) = (u16::try_from(coord.0), u16::try_from(coord.1)) else {
            return;
        };
        for (handle, holder, offer) in module_bridge_offers(&self.trigger_runtime, (x, y)) {
            self.apply_module_offer(rules, frame_effects, handle, holder, offer);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn tag_dispatch_trace_for_test(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> &[(usize, i32)] {
    &triggers.dispatch_trace
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear_tag_dispatch_trace_for_test(
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
) {
    triggers.dispatch_trace.clear();
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn trigger_local_is_set_for_test(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    index: u32,
) -> bool {
    triggers.locals_set.contains(&index)
}

#[cfg(any(test, feature = "test-support"))]
pub fn cell_trigger_tag_for_test(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    cell: crate::map::cell_index::NativeCellIdentity,
) -> Option<usize> {
    triggers.cell_tags.get(&cell).copied()
}

impl Simulation {
    /// Foot4D8978..4D8A6B, reached from the unique Arrival per-cell owner.
    /// Cell5657A0 and its Tag pointer are retained before the first callback;
    /// each raise re-reads the actor's packed Location cell. Bridge100/400
    /// requires OnBridge8C. This does not invent a Fly per-cell producer.
    /// Source: tools/spatial_oracle/tag_lifecycle.py --entered-cell-events
    /// and --spy-entry-events;
    /// original Steam gamemd. No own RNG/timer/detach.
    pub(crate) fn dispatch_foot_cell_tag_events(
        &mut self,
        actor: u64,
        mut context: crate::sim::world::UninitContext<'_>,
    ) {
        let Some((entity, status)) = self.substrate.entities.get_with_status(actor) else {
            return;
        };
        let cell = crate::sim::movement::coord_cell(
            crate::sim::movement::ground_pose::position_world_coord(&entity.position),
        );
        let Some(terrain) = self.map.resolved_terrain.as_ref() else {
            return;
        };
        let trigger_count = self.trigger_runtime.tables().trigger_types.len();
        let has_event24 = match self.trigger_runtime.has_event24_cache {
            Some((len, has)) if len == trigger_count => has,
            _ => {
                let has = self.trigger_runtime.tables().any_trigger_has_event(24);
                self.trigger_runtime.has_event24_cache = Some((trigger_count, has));
                has
            }
        };
        if self.trigger_runtime.cell_tags.is_empty()
            && !has_event24
            && terrain.native_fixed_cell_index(cell.0, cell.1).is_some()
        {
            self.trigger_runtime.map_cursor = self.trigger_runtime.map_tags.len() as i32;
            return;
        }
        let mut identity = NativeCellQuery::canonical(terrain).lookup(cell);
        let direct_tag = (terrain.native_cell_flags(identity) & 0x500 == 0 || status.on_bridge())
            .then(|| self.trigger_runtime.cell_tags.get(&identity).copied())
            .flatten();
        let mut effects = Vec::new();
        if let Some(tag) = direct_tag {
            for kind in [1, 59] {
                let Some(entity) = self.substrate.entities.get_if_object_alive(actor) else {
                    break;
                };
                let cell = crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        actor: Some(actor),
                        cell,
                        ..Default::default()
                    },
                    &mut effects,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
        }
        //4D8A14..4D8A6B: re-read the Infantry/Agent admission after1/59,
        //then send53 and54 to the cached CellTag. Admission is checked once;
        //each callback re-reads Location even if53 detached that Tag. Its
        //remaining nonpending linked Triggers may still register54.
        let rules = context.rules();
        if let Some(tag) = direct_tag
            && self
                .substrate
                .entities
                .get_if_object_alive(actor)
                .is_some_and(|entity| {
                    entity.category() == crate::map::entities::EntityCategory::Infantry
                        && self
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|ty| ty.agent)
                })
        {
            for kind in [53, 54] {
                let Some(entity) = self.substrate.entities.get_if_object_alive(actor) else {
                    break;
                };
                let cell = crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        actor: Some(actor),
                        cell,
                        ..Default::default()
                    },
                    &mut effects,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
        }
        //4D8A70..4D8B66: a missing/inadmissible direct CellTag does not
        //suppress line checks. Scan each complete native cell-array row/column,
        //looking up the live attachment at every slot. Input Location is
        //re-read for every callback while the traversal uses the initial XY.
        for kind in [25, 26] {
            let Some(terrain) = self.map.resolved_terrain.as_ref() else {
                break;
            };
            let flag = if kind == 25 { 0x100000 } else { 0x200000 };
            if terrain.native_cell_flags(identity) & flag == 0 {
                continue;
            }
            let bounds =
                crate::sim::cell_rect::native_start_bounds_from_session(self.session(), terrain);
            let count = if kind == 25 {
                bounds.width
            } else {
                bounds.height
            };
            for offset in 0..count {
                let Some(terrain) = self.map.resolved_terrain.as_ref() else {
                    break;
                };
                let queried = if kind == 25 {
                    (bounds.min_rx.wrapping_add(offset) as i16, cell.1)
                } else {
                    (cell.0, bounds.min_ry.wrapping_add(offset) as i16)
                };
                let selected = NativeCellQuery::canonical(terrain).lookup(queried);
                //The horizontal loop stores every last lookup into the retained
                //Cell slot4D8AAC; vertical admission then reads that same slot.
                if kind == 25 {
                    identity = selected;
                }
                let Some(tag) = self.trigger_runtime.cell_tags.get(&selected).copied() else {
                    continue;
                };
                let Some(live) = self.trigger_runtime.tag(tag) else {
                    continue;
                };
                if !self
                    .trigger_runtime
                    .tables()
                    .has_event(live.type_index, kind)
                {
                    continue;
                }
                let Some(entity) = self.substrate.entities.get_if_object_alive(actor) else {
                    break;
                };
                let cell = crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        actor: Some(actor),
                        cell,
                        ..Default::default()
                    },
                    &mut effects,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
        }
        // Foot4D8B66..4D8CA5 scans the live Map tag vector with the shared
        // A83DBC cursor. Actions may detach a tag, destroy one (adjusting this
        // cursor), or enter another cell synchronously. Neither a snapshot of
        // the vector nor a local index preserves those callbacks' behavior.
        if !has_event24 {
            self.trigger_runtime.map_cursor = self.trigger_runtime.map_tags.len() as i32;
            return;
        }
        self.trigger_runtime.map_cursor = 0;
        while let Some(&tag) = self
            .trigger_runtime
            .map_tags
            .get(self.trigger_runtime.map_cursor as usize)
        {
            let attached = self.trigger_runtime.tag(tag).and_then(|live| {
                self.trigger_runtime
                    .tables()
                    .has_event(live.type_index, 24)
                    .then_some(live.attached_cell)
            });
            if let Some(attached) = attached {
                let reachable = (|| {
                    //4D8BAA copies vt+4C's Head_To coordinate before +BC
                    //obtains its own coordinate/layer. A paid head is not
                    //the object's physical Location.
                    let destination = crate::sim::movement::coord_cell(
                        foot_navigation_coordinate(
                            &self.substrate.entities,
                            self.map.resolved_terrain.as_ref(),
                            actor,
                        )
                        .ok()?,
                    );
                    let (entity, status) = self.substrate.entities.get_with_status(actor)?;
                    let current =
                        crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                    let in_tube = entity.active_tube().is_some();
                    let head = if in_tube {
                        current
                    } else {
                        foot_navigation_coordinate(
                            &self.substrate.entities,
                            self.map.resolved_terrain.as_ref(),
                            actor,
                        )
                        .ok()?
                    };
                    let terrain = self.map.resolved_terrain.as_ref()?;
                    let cells = NativeCellQuery::canonical(terrain);
                    let destination_bridge =
                        crate::sim::movement::ground_pose::navigation_should_be_on_bridge(
                            &cells,
                            head,
                            current,
                            status.on_bridge(),
                            in_tube,
                        )
                        .ok()?;
                    //4D8BF4..4D8C39: the Tag's cell is the SOURCE, with its
                    //raw structural bridge bit. Map56D100's fringe shortcuts
                    //are asymmetric; do not reverse these endpoints.
                    let source_bridge = cells.flags(cells.lookup(attached)) & 0x100 != 0;
                    let movement_zone = self.object_type(entity.type_ref(), rules)?.movement_zone;
                    self.map.zone_grid.as_ref()?.can_reach_native(
                        &cells,
                        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(attached),
                        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(destination),
                        movement_zone,
                        source_bridge,
                        destination_bridge,
                        false,
                        self.playfield_bounds()?,
                        map_size_diamond(self.playfield_bounds(), self.playfield_size_height())?,
                    )
                })();
                if reachable == Some(true) {
                    //4D8C4D re-reads vt+4C for the event payload. Do not
                    //add an Alive gate: earlier callbacks may have changed a
                    //retained actor. Stop only when its storage is gone.
                    let Ok(coordinate) = foot_navigation_coordinate(
                        &self.substrate.entities,
                        self.map.resolved_terrain.as_ref(),
                        actor,
                    ) else {
                        break;
                    };
                    self.dispatch_live_tag_event(
                        tag,
                        TagEventInput {
                            kind: 24,
                            actor: Some(actor),
                            cell: crate::sim::movement::coord_cell(coordinate),
                            ..Default::default()
                        },
                        &mut effects,
                        rules,
                        context.registry(),
                        context.effects(),
                    );
                }
            }
            self.trigger_runtime.map_cursor = self.trigger_runtime.map_cursor.wrapping_add(1);
        }
        self.publish_trigger_effects(effects);
        // Wasm module triggers bound to a cell on the arrival cell's row or
        // column (events 25 and 26, RFC 0001 appendix 4.1), after the map's.
        if self.trigger_runtime.module_listens(25) || self.trigger_runtime.module_listens(26) {
            raise_module_line_events(
                &mut self.substrate.call_follow_ups,
                &self.trigger_runtime,
                actor,
                cell,
            );
            self.apply_call_follow_ups(context.rules(), context.effects());
        }
        // Ordinary Fly ingress remains unproven.
    }
}

pub(super) fn trigger_action_context(
    interner: &StringInterner,
    houses: &Houses,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    type_index: usize,
    live_index: Option<usize>,
    input: TagEventInput,
    rules: &crate::rules::ruleset::RuleSet,
) -> TriggerActionContext {
    TriggerActionContext {
        live_index,
        input,
        incoming_house: resolve_trigger_house(
            interner,
            houses,
            triggers.tables().trigger_types[type_index].owner.as_deref(),
            rules,
        ),
    }
}

/// Resources shared by a live Tag dispatch, its nested Force calls, and
/// a dispatch resumed after a campaign movie.
pub(super) struct TriggerDispatch<'a, 'frame> {
    world: &'a mut Simulation,
    effects: &'a mut Vec<TriggerEffect>,
    rules: &'a crate::rules::ruleset::RuleSet,
    overlay_registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &'a mut FrameEffects<'frame>,
}

impl<'a, 'frame> TriggerDispatch<'a, 'frame> {
    pub(super) fn new(
        world: &'a mut Simulation,
        effects: &'a mut Vec<TriggerEffect>,
        rules: &'a crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &'a mut FrameEffects<'frame>,
    ) -> Self {
        Self {
            world,
            effects,
            rules,
            overlay_registry,
            frame_effects,
        }
    }

    fn spring_live_trigger(&mut self, index: usize, input: TagEventInput) -> bool {
        //7265C0 deliberately does not call RegisterEvent. Force22 springs
        // directly, but disabled/pending instances still reject it.
        let Some(trigger) = self.world.trigger_runtime.trigger(index) else {
            return false;
        };
        if !trigger.enabled || trigger.pending {
            return false;
        }
        if self.world.trigger_runtime.spring_depth >= MAX_TRIGGER_SPRING_DEPTH {
            return false;
        }
        let type_index = trigger.type_index;
        if self.world.trigger_runtime.spring_depth == 0 {
            self.world.trigger_runtime.spring_actions_left = MAX_TRIGGER_SPRING_ACTIONS;
        }
        self.world.trigger_runtime.spring_depth += 1;
        #[cfg(any(test, feature = "dev-overlays"))]
        let record = trace_spring(
            &self.world.substrate.entities,
            &self.world.interner,
            &mut self.world.trigger_runtime,
            self.world.session.binary_frame(),
            index,
            type_index,
            input,
        );
        let result = self.run_spring_actions(SpringCursor {
            index,
            type_index,
            input,
            ordinal: 0,
            result: false,
            #[cfg(any(test, feature = "dev-overlays"))]
            record,
        });
        self.world.trigger_runtime.spring_depth -= 1;
        result
    }

    fn run_spring_actions(&mut self, mut cursor: SpringCursor) -> bool {
        let SpringCursor {
            index,
            type_index,
            input,
            ..
        } = cursor;
        let count = self.world.trigger_runtime.tables().trigger_types[type_index]
            .actions
            .len();
        for ordinal in cursor.ordinal..count {
            if self.world.trigger_runtime.spring_actions_left == 0 {
                break;
            }
            self.world.trigger_runtime.spring_actions_left -= 1;
            //7265E7..726602 repeats the authored Country lookup for every
            //action and preserves Spring's incoming actor and packed Cell.
            let context = trigger_action_context(
                &self.world.interner,
                &self.world.houses,
                &self.world.trigger_runtime,
                type_index,
                Some(index),
                input,
                self.rules,
            );
            // An owned copy: the action runs through `&mut self`, and the
            // Tag events it raises write the same definitions (each event's
            // retained House, Event+54), so it cannot stay borrowed. Dropping
            // the copy means moving `RuntimeEvent::retained_house` out of
            // `RuntimeDefinitions`, which changes the saved snapshot layout
            // and the order `hash_definitions` feeds the state hash.
            let action = self.world.trigger_runtime.tables().trigger_types[type_index].actions
                [ordinal]
                .clone();
            #[cfg(any(test, feature = "dev-overlays"))]
            if let (Some((_, seq)), Some(trace)) =
                (cursor.record, self.world.trigger_runtime.trace.as_mut())
            {
                trace.parents.push((seq, ordinal));
            }
            let handled = self.world.apply_live_trigger_action(
                &action,
                context,
                self.effects,
                self.rules,
                self.overlay_registry,
                self.frame_effects,
            );
            #[cfg(any(test, feature = "dev-overlays"))]
            if let (Some((record, _)), Some(trace)) =
                (cursor.record, self.world.trigger_runtime.trace.as_mut())
            {
                trace.parents.pop();
                trace.springs[record]
                    .actions
                    .push((action.entry.kind, handled));
            }
            cursor.result |= handled;
            if self.world.trigger_runtime.movie.waiting {
                cursor.ordinal = ordinal + 1;
                let result = cursor.result;
                self.world
                    .trigger_runtime
                    .defer_for_movie(MovieContinuation::Spring(cursor));
                return result;
            }
        }
        cursor.result
    }
    pub(super) fn run_forced_triggers(&mut self, target: usize, mut ordinal: usize) {
        // Execute6DF0E7 passes a null object and the empty Cell. Re-read
        // registry length after each Spring, whose receipt Force22 ignores.
        while ordinal < self.world.trigger_runtime.trigger_order.len() {
            let live = self.world.trigger_runtime.trigger_order[ordinal];
            ordinal += 1;
            if self
                .world
                .trigger_runtime
                .trigger(live)
                .is_some_and(|trigger| trigger.type_index == target)
            {
                self.spring_live_trigger(live, TagEventInput::default());
                if self.world.trigger_runtime.movie.waiting {
                    self.world
                        .trigger_runtime
                        .defer_for_movie(MovieContinuation::Force { target, ordinal });
                    break;
                }
            }
        }
    }

    fn run_tag_dispatch(&mut self, mut cursor: TagCursor) -> bool {
        let TagCursor {
            index,
            input,
            repeat,
            ..
        } = cursor;
        // Tag6E53A0 handles the repeat/attachment receipt after Spring
        // returns, including one-shot triggers that have played a movie.
        loop {
            if let Some(trigger) = cursor.retire_trigger.take() {
                Simulation::mark_live_trigger_for_delete(
                    &mut self.world.substrate,
                    &mut self.world.trigger_runtime,
                    trigger,
                );
            }
            // Action70 can immediately destroy this Tag through a nested
            // Spring. A destroyed Tag has no next link or cleanup to visit.
            let Some(tag) = self.world.trigger_runtime.tag(index) else {
                return cursor.fired;
            };
            let Some(&trigger) = tag.triggers.get(cursor.position) else {
                break;
            };
            cursor.position += 1;
            if !register_live_trigger_event(
                self.world.buildup_bypass_active(),
                &self.world.substrate.entities,
                &self.world.interner,
                &self.world.session,
                &mut self.world.scenario_rng,
                &*self.world.team_script_vm,
                &self.world.houses,
                self.world.map.resolved_terrain.as_ref(),
                &self.world.power_states,
                &mut self.world.trigger_runtime,
                trigger,
                input,
                repeat == 2,
                self.rules,
            ) {
                continue;
            }
            match repeat {
                0 => {
                    cursor.detach_attachment = true;
                    cursor.detach_all = true;
                    cursor.retire_trigger = Some(trigger);
                }
                1 if self
                    .world
                    .trigger_runtime
                    .tag(index)
                    .is_some_and(|tag| tag.refs == 1) =>
                {
                    cursor.detach_all = true;
                    cursor.retire_trigger = Some(trigger);
                }
                1 => {
                    // 0x006E5463 takes the next link without Spring when
                    // more than one object still holds this repeat-on-all Tag.
                    cursor.detach_attachment = true;
                    continue;
                }
                2 => {}
                _ => continue,
            }
            cursor.fired = true;
            self.spring_live_trigger(trigger, input);
            if self.world.trigger_runtime.movie.waiting {
                self.world
                    .trigger_runtime
                    .defer_for_movie(MovieContinuation::Tag(cursor));
                return true;
            }
        }
        self.world.trigger_runtime.tags[index]
            .as_mut()
            .expect("the Tag was checked live just above")
            .dispatch_guard = false;
        let object = input.actor;
        let cell = input.cell;
        if cursor.detach_attachment {
            if let Some(object) = object
                && self.world.trigger_runtime.object_tag(object) == Some(index)
            {
                self.world
                    .trigger_runtime
                    .replace_trigger_tag_attachment(TagAttachment::Object(object), None);
            }
            if cell != (0, 0) {
                let identity =
                    Simulation::trigger_cell_identity(&self.world.map.resolved_terrain, cell);
                self.world
                    .trigger_runtime
                    .replace_cell_trigger_tag(identity, None);
            }
        }
        if cursor.detach_all {
            self.world.trigger_runtime.detach_live_tag(index);
            self.world.substrate.pending_delete.queue_tag(index);
        }
        cursor.fired
    }
}

impl Simulation {
    /// [`Self::dispatch_live_tag_event`] for an event of `kind` with no
    /// actor, source or cell.
    #[cfg(any(test, feature = "test-support"))]
    pub fn dispatch_live_tag_event_for_test(
        &mut self,
        index: usize,
        kind: i32,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.dispatch_live_tag_event(
            index,
            TagEventInput::of_kind_for_test(kind),
            effects,
            rules,
            overlay_registry,
            frame_effects,
        )
    }

    pub(super) fn dispatch_live_tag_event(
        &mut self,
        index: usize,
        input: TagEventInput,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if self.trigger_runtime.movie.waiting {
            self.trigger_runtime
                .movie
                .later_tags
                .push_back((index, input));
            return false;
        }
        #[cfg(any(test, feature = "test-support"))]
        self.trigger_runtime
            .dispatch_trace
            .push((index, input.kind));
        #[cfg(any(test, feature = "dev-overlays"))]
        if self.trigger_runtime.tag(index).is_some()
            && let Some(trace) = self.trigger_runtime.trace.as_mut()
        {
            let parent = trace.parents.last().copied();
            if parent.is_some() || !trace.window {
                let seq = trace.next_seq();
                trace.events.push(TriggerTraceEvent::Dispatch {
                    seq,
                    binary_frame: self.session.binary_frame(),
                    parent,
                    tag: index,
                    kind: input.kind,
                    force: input.force,
                    actor: input.actor,
                    cell: input.cell,
                });
            }
        }
        let Some(tag) = self.trigger_runtime.tag(index) else {
            return false;
        };
        if self.buildup_bypass_active() || tag.pending || tag.dispatch_guard {
            return false;
        }
        let repeat = self.trigger_runtime.tables().tag_types[tag.type_index].repeat;
        self.trigger_runtime.tags[index]
            .as_mut()
            .expect("the Tag was read live just above")
            .dispatch_guard = true;
        TriggerDispatch::new(self, effects, rules, overlay_registry, frame_effects)
            .run_tag_dispatch(TagCursor {
                index,
                input,
                repeat,
                position: 0,
                fired: false,
                detach_attachment: false,
                detach_all: false,
                retire_trigger: None,
            })
    }

    /// The 50 Scenario global values, read as the campaign carry-over record
    /// copies their bytes (`0x004C6187..0x004C61A1`).
    pub fn global_variables(&self) -> [bool; SCENARIO_GLOBAL_COUNT] {
        global_variables(&self.trigger_runtime)
    }
}

/// The 50 Scenario global values, read as the campaign carry-over record
/// copies their bytes (`0x004C6187..0x004C61A1`).
pub fn global_variables(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> [bool; SCENARIO_GLOBAL_COUNT] {
    triggers.check_attached();
    std::array::from_fn(|index| triggers.globals_set.contains(&(index as u32)))
}

impl Simulation {
    /// Controlled campaign capture input through SetGlobal689670, including
    /// its ordinary Tag timer resets. This does not replace the incoming
    /// carry-over record; Victory4C6180 must capture it normally.
    #[cfg(feature = "dev-overlays")]
    pub fn dev_set_scenario_global(&mut self, index: i32, set: bool) {
        dev_set_scenario_global(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            index,
            set,
        )
    }
}

/// Controlled campaign capture input through SetGlobal689670, including
/// its ordinary Tag timer resets. This does not replace the incoming
/// carry-over record; Victory4C6180 must capture it normally.
#[cfg(feature = "dev-overlays")]
pub fn dev_set_scenario_global(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    index: i32,
    set: bool,
) {
    Simulation::set_trigger_variable(session, &mut *rng, &mut *triggers, true, index, set);
}

enum PollDispatch {
    Skip,
    Once,
    All,
}

impl Simulation {
    /// Sets scenario global or local variable `index` (`set`) as a map
    /// trigger's action does (`Self::set_trigger_variable`), resetting
    /// the Tag timers waiting on it. `false` for an index out of range.
    pub fn set_scenario_variable(&mut self, global: bool, index: i32, set: bool) -> bool {
        Self::set_trigger_variable(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            global,
            index,
            set,
        )
    }

    /// Shared Scenario SetGlobal689670/SetLocal689910 mutation, including
    /// Tag timer resets. Trigger and Team scripts use this same owner.
    pub(crate) fn set_trigger_variable(
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        trigger_runtime: &mut TriggerRuntime,
        global: bool,
        index: i32,
        set: bool,
    ) -> bool {
        let count = if global { SCENARIO_GLOBAL_COUNT } else { 100 };
        if !(0..count as i32).contains(&index) {
            return false;
        }
        #[cfg(any(test, feature = "dev-overlays"))]
        Self::trace_event(
            trigger_runtime,
            session.binary_frame(),
            |seq, binary_frame, parent| TriggerTraceEvent::Variable {
                seq,
                binary_frame,
                parent,
                global,
                index,
                set,
            },
        );
        let values = if global {
            &mut trigger_runtime.globals_set
        } else {
            &mut trigger_runtime.locals_set
        };
        let previous = values.contains(&(index as u32));
        if set {
            values.insert(index as u32);
        } else {
            values.remove(&(index as u32));
        }
        if previous != set {
            // Wasm module `VariablePoll` timers reset as Tag timers do
            // (RFC 0001 appendix 4.4); variable IDs 0..99 locals, 100..149
            // globals.
            if trigger_runtime.module_listens(vera20k_wasm_ext_abi::triggers::EVENT_VARIABLE_POLL) {
                let id = if global { 100 + index } else { index };
                trigger_runtime
                    .module
                    .reset_variable_polls(id, session.binary_frame());
            }
            trigger_runtime.dirty[0] = true;
            let events = if global { [27, 28] } else { [36, 37] };
            //689670/689910 -> Tag6E57F0/6E5820 ->7263A0/7263D0:
            // Tag registry order, then each reversed live chain, including
            // disabled instances. This differs from Enable53's global array.
            let mut tag_ordinal = 0;
            while tag_ordinal < trigger_runtime.tag_order.len() {
                let tag = trigger_runtime.tag_order[tag_ordinal];
                // Timer resets change no Tag chain: walk it in place.
                let mut position = 0;
                while let Some(&live) = trigger_runtime
                    .tag(tag)
                    .and_then(|tag| tag.triggers.get(position))
                {
                    position += 1;
                    let typ = trigger_runtime
                        .trigger(live)
                        .expect("a live Tag chains only live Triggers")
                        .type_index;
                    if trigger_runtime.tables().trigger_types[typ]
                        .events
                        .iter()
                        .any(|e| events.contains(&e.condition.kind) && e.condition.value == index)
                    {
                        Self::reset_trigger_timers(session, scenario_rng, trigger_runtime, live);
                    }
                }
                tag_ordinal += 1;
            }
        }
        previous
    }

    /// Logic55AFB0 reads the mutable list length and dirty bytes afresh for
    /// every Tag. A removed current Tag shifts the next entry, which is skipped
    /// until the next visit; an enabled later Tag can fire during this pass.
    /// `rules` are the frame's bound match rules, which action callbacks share
    /// with ordinary Techno runtime calculations.
    pub fn advance_triggers(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Vec<TriggerEffect> {
        let mut effects = Vec::new();
        #[cfg(any(test, feature = "dev-overlays"))]
        Self::trace_event(
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            |seq, binary_frame, _| TriggerTraceEvent::Poll {
                seq,
                binary_frame,
                end: false,
            },
        );
        self.trigger_runtime.logic_cursor = 0;
        self.run_trigger_poll(&mut effects, rules, overlay_registry, frame_effects);
        effects
    }

    /// Of the stock poll kinds, only crate pickup depends on the incoming
    /// kind, and it is always tried first when admitted. A failed dispatch
    /// can therefore cover later polls if its writes cannot change them.
    fn stock_poll_dispatch(&self, tag_index: usize) -> PollDispatch {
        let Some(tag) = self.trigger_runtime.tag(tag_index) else {
            return PollDispatch::Skip;
        };
        if tag.pending || tag.dispatch_guard {
            return PollDispatch::Skip;
        }
        let tables = self.trigger_runtime.tables();
        // Repeat-on-all and unknown modes can register successfully without
        // firing. Each registration can reset a timer and consume randomness.
        if !matches!(tables.tag_types[tag.type_index].repeat, 0 | 2) {
            return PollDispatch::All;
        }
        let frame = self.session.binary_frame() as i32;
        let mut dispatch = PollDispatch::Skip;
        for &live_index in &tag.triggers {
            let Some(live) = self.trigger_runtime.trigger(live_index) else {
                continue;
            };
            if !live.enabled || live.pending {
                continue;
            }
            let Some(trigger_type) = tables.trigger_types.get(live.type_index) else {
                return PollDispatch::All;
            };
            // Completion bits wrap. A later event can complete an earlier
            // failed condition for the next poll. Check every linked trigger.
            if trigger_type.events.len() > u32::BITS as usize {
                return PollDispatch::All;
            }
            // A restored crate condition can carry a house. If it matches
            // only the first poll, a later poll can forward a different one.
            if self.trigger_runtime.dirty[3]
                && trigger_type
                    .events
                    .iter()
                    .any(|event| event.condition.kind == 50 && event.retained_house.is_some())
            {
                return PollDispatch::All;
            }
            if matches!(dispatch, PollDispatch::Once) {
                continue;
            }
            let mut all_completed = true;
            for (ordinal, event) in trigger_type.events.iter().enumerate() {
                // Even a completed event can forward its retained house.
                if event.retained_house.is_some() {
                    dispatch = PollDispatch::Once;
                    break;
                }
                if live.completed & (1u32 << ordinal) != 0 {
                    continue;
                }
                all_completed = false;
                if !matches!(event.condition.kind, 13 | 51) || live.timer.expired(frame) {
                    dispatch = PollDispatch::Once;
                    break;
                }
            }
            if all_completed {
                dispatch = PollDispatch::Once;
            }
        }
        dispatch
    }

    fn run_trigger_poll(
        &mut self,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        // Keep the full poll loop for Ares, while a movie is waiting (each
        // dispatch queues its own continuation), and while the dev trigger
        // trace is recording the native call sequence.
        #[cfg(any(test, feature = "dev-overlays"))]
        let traced = self.trigger_runtime.trace.is_some();
        #[cfg(not(any(test, feature = "dev-overlays")))]
        let traced = false;
        while let Some(&tag) = self
            .trigger_runtime
            .logic_tags
            .get(self.trigger_runtime.logic_cursor as usize)
        {
            let mut dispatch = if ares || traced || self.trigger_runtime.movie.waiting {
                PollDispatch::All
            } else {
                self.stock_poll_dispatch(tag)
            };
            for kind in [50, 27, 28, 36, 37, 45, 46, 13, 51, 14] {
                let admit = match kind {
                    50 => self.trigger_runtime.dirty[3],
                    27 | 28 | 36 | 37 => self.trigger_runtime.dirty[0],
                    45 | 46 => self.trigger_runtime.dirty[2],
                    // Earlier actions can restart the timer in this poll.
                    14 => self.session.scenario_timer_elapsed(),
                    _ => true,
                };
                if !admit {
                    continue;
                }
                if matches!(dispatch, PollDispatch::Skip) {
                    // The test trace records admitted kinds, including those
                    // that do not need an actual dispatch.
                    #[cfg(any(test, feature = "test-support"))]
                    self.trigger_runtime.dispatch_trace.push((tag, kind));
                    continue;
                }
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.trigger_runtime.poll_dispatch_calls += 1;
                }
                if self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        ..Default::default()
                    },
                    effects,
                    rules,
                    overlay_registry,
                    frame_effects,
                ) {
                    break;
                }
                if matches!(dispatch, PollDispatch::Once) {
                    dispatch = PollDispatch::Skip;
                }
            }
            if self.trigger_runtime.movie.waiting {
                self.trigger_runtime
                    .defer_for_movie(MovieContinuation::Poll);
                return;
            }
            self.trigger_runtime.logic_cursor = self.trigger_runtime.logic_cursor.wrapping_add(1);
        }
        self.session.finish_scenario_timer_poll();
        self.trigger_runtime.dirty = [false; 4];
        #[cfg(any(test, feature = "dev-overlays"))]
        Self::trace_event(
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            |seq, binary_frame, _| TriggerTraceEvent::Poll {
                seq,
                binary_frame,
                end: true,
            },
        );
    }

    pub fn trigger_movie_waiting(&self) -> bool {
        self.trigger_runtime.movie.waiting
    }

    pub(crate) fn resume_trigger_movie_actions(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.trigger_runtime.movie.waiting = false;
        let mut effects = Vec::new();
        let mut continuations =
            std::mem::take(&mut self.trigger_runtime.movie.continuations).into_iter();
        while let Some((depth, continuation)) = continuations.next() {
            self.trigger_runtime.spring_depth = depth;
            let mut dispatch =
                TriggerDispatch::new(self, &mut effects, rules, overlay_registry, frame_effects);
            match continuation {
                MovieContinuation::Spring(cursor) => {
                    dispatch.run_spring_actions(cursor);
                }
                MovieContinuation::Force { target, ordinal } => {
                    dispatch.run_forced_triggers(target, ordinal);
                }
                MovieContinuation::Tag(cursor) => {
                    dispatch.run_tag_dispatch(cursor);
                }
                MovieContinuation::Poll => {
                    self.trigger_runtime.logic_cursor =
                        self.trigger_runtime.logic_cursor.wrapping_add(1);
                    self.run_trigger_poll(&mut effects, rules, overlay_registry, frame_effects);
                }
            }
            if self.trigger_runtime.movie.waiting {
                self.trigger_runtime
                    .movie
                    .continuations
                    .extend(continuations);
                break;
            }
        }
        self.trigger_runtime.spring_depth = 0;
        while !self.trigger_runtime.movie.waiting {
            let Some((tag, input)) = self.trigger_runtime.movie.later_tags.pop_front() else {
                break;
            };
            self.dispatch_live_tag_event(
                tag,
                input,
                &mut effects,
                rules,
                overlay_registry,
                frame_effects,
            );
        }
        self.publish_trigger_effects(effects);
    }
}
