//! VERA's endless build: Ctrl + left click on an infantry, vehicle or
//! aircraft cameo keeps that type building until it is cancelled.
//!
//! Not native: gamemd's `SelectClass::Action @ 0x006AAD00` ignores modifiers
//! on a left press. Like Shift-Click Batch Queue it is part of the player's
//! `[VERA] ShiftQueue=` option and off by default.
//!
//! The repeat lives only on the clicking machine. It issues ordinary PRODUCE
//! events through [`super::commands::queue_build_by_type`], so other players,
//! replays and the sync hash see nothing but repeated clicks, and the
//! factory's own `[General] MaximumQueuedObjects=` and build-limit checks still
//! decide every copy. A new world clears the repeats; the player's ShiftQueue
//! option stays selected.
//!
//! With `PerFactoryQueues=yes` a repeat keeps the factory scope selected when
//! it was turned on (empty for ALL), counts only that scope's copies, keeps
//! one per factory in it plus one waiting, and its top-ups are refused
//! without a sound (docs/en/multi-factory-production.md).

use crate::app::input::commands::CommandBus;
use crate::app::input::state::MatchInputState;
use crate::app::ui_sound::UiSounds;
use crate::sim::production::{BuildQueueState, ProductionCategory, QueueItemView};

/// Copies of a repeated type kept in its strip: the running build plus one
/// waiting behind it, so the factory never idles between two units while the
/// next PRODUCE crosses the network.
const KEPT_COPIES: usize = 2;

/// Ticks to wait for an issued PRODUCE to show up in the queue before trying
/// again. A refused copy (build limit, full queue, lost prerequisite) is thus
/// retried about every three seconds instead of every frame.
const RETRY_TICKS: u64 = 45;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Repeat {
    type_id: String,
    category: ProductionCategory,
    /// `PerFactoryQueues=yes`: the factories selected when it was turned on
    /// (sorted; empty for ALL). `None` in stock play.
    scope: Option<Vec<u64>>,
    /// The tick and the type's queue count when the last copy was issued.
    issued: Option<(u64, usize)>,
}

/// The types the local player has set to build endlessly.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct BuildRepeat {
    types: Vec<Repeat>,
}

impl BuildRepeat {
    pub fn is_repeating(&self, type_id: &str, category: ProductionCategory) -> bool {
        self.types
            .iter()
            .any(|repeat| repeat.type_id == type_id && repeat.category == category)
    }

    /// Turn the repeat for `type_id` on or off; answers whether it is now on.
    /// `scope` is the per-factory scope it keeps, `None` in stock play.
    pub fn toggle(
        &mut self,
        type_id: &str,
        category: ProductionCategory,
        scope: Option<Vec<u64>>,
    ) -> bool {
        if self.stop(type_id, category) {
            return false;
        }
        self.types.push(Repeat {
            type_id: type_id.to_string(),
            category,
            scope,
            issued: None,
        });
        true
    }

    /// End the repeat for `type_id`; answers whether it was on.
    pub fn stop(&mut self, type_id: &str, category: ProductionCategory) -> bool {
        let before = self.types.len();
        self.types
            .retain(|repeat| repeat.type_id != type_id || repeat.category != category);
        self.types.len() != before
    }

    /// The types that need one more PRODUCE this tick, with the scope it
    /// goes to, given the local player's queue. `kept` answers how many
    /// copies a repeat keeps: [`KEPT_COPIES`] in stock play. Each answer is
    /// recorded as issued.
    fn due(
        &mut self,
        tick: u64,
        queue: &[QueueItemView],
        interned: impl Fn(&str) -> Option<crate::sim::intern::InternedId>,
        kept: impl Fn(ProductionCategory, Option<&[u64]>) -> usize,
    ) -> Vec<(String, ProductionCategory, Option<Vec<u64>>)> {
        let mut due = Vec::new();
        for repeat in &mut self.types {
            let Some(type_iid) = interned(&repeat.type_id) else {
                continue;
            };
            let copies: Vec<_> = queue
                .iter()
                .filter(|item| {
                    item.type_id == type_iid
                        && item.queue_category == repeat.category
                        && repeat
                            .scope
                            .as_ref()
                            .is_none_or(|scope| item.source.shown_in(scope))
                })
                .collect();
            // A held build stays held: the player paused it on purpose.
            if copies
                .iter()
                .any(|item| item.state == BuildQueueState::Paused)
            {
                continue;
            }
            let count = copies.len();
            if let Some((at, count_then)) = repeat.issued
                && count <= count_then
                && tick < at + RETRY_TICKS
            {
                continue;
            }
            repeat.issued = None;
            if count < kept(repeat.category, repeat.scope.as_deref()) {
                repeat.issued = Some((tick, count));
                due.push((
                    repeat.type_id.clone(),
                    repeat.category,
                    repeat.scope.clone(),
                ));
            }
        }
        due
    }
}

/// Whether Ctrl + left click may repeat a type of this strip: every mobile
/// unit strip (infantry, vehicles, naval ships, and aircraft).
pub fn repeats(category: ProductionCategory) -> bool {
    matches!(
        category,
        ProductionCategory::Infantry
            | ProductionCategory::Vehicle
            | ProductionCategory::Ship
            | ProductionCategory::Aircraft
    )
}

/// A held build has a dedicated resume action. A stop remains available
/// even after reaching the limit or losing a prerequisite.
pub fn accepts_hud_quantity(
    category: ProductionCategory,
    enabled: bool,
    at_limit: bool,
    held: bool,
    stopping: bool,
) -> bool {
    repeats(category) && (stopping || (enabled && !at_limit && !held))
}

/// Top up every repeated type once per game frame, before the frame's logic.
pub fn top_up(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    sounds: &mut UiSounds,
) {
    if input.build_repeat().types.is_empty() {
        return;
    }
    let Some(tick) = bus
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.session().tick())
    else {
        return;
    };
    let rules = bus.rules();
    let queue = crate::app::match_runtime::tactical_queries::local_queue_view_for(
        bus.sim_runtime,
        rules,
    );
    // Per-factory: each repeated type's factory kind, and the local factories.
    let slots = super::per_factory::factory_slots(bus.sim_runtime);
    let kept = |category: ProductionCategory, scope: Option<&[u64]>| match scope {
        None => KEPT_COPIES,
        Some(scope) => {
            let factories = if scope.is_empty() {
                slots
                    .iter()
                    .filter(|slot| slot.queue_category == category)
                    .count()
            } else {
                scope.len()
            };
            factories.max(1) + 1
        }
    };
    let due = {
        let sim = bus
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation);
        let interned = |name: &str| sim.and_then(|sim| sim.interner().get(name));
        let repeat = input.build_repeat_mut();
        repeat.due(tick, &queue, interned, kept)
    };
    for (type_id, category, scope) in due {
        // A capped unit can reach its limit after repeat was armed.
        // Leave it selected but wait for capacity before issuing a refill.
        #[cfg(target_os = "android")]
        if let Some(runtime) = bus.sim_runtime.runtime()
            && let Some(owner) = bus.command_owner()
            && let Some(owner) = runtime.simulation.interner().get(&owner)
            && let Some(rules) = bus.rules()
            && let Some(object) = rules.object_in_category(category.object_category(), &type_id)
            && crate::sim::production::cameo_draw_state(&runtime.simulation, rules, owner, object)
                .at_build_limit
        {
            continue;
        }
        match scope {
            Some(scope) => {
                super::commands::queue_build_in_scope(bus, sounds, &type_id, category, scope, true)
            }
            None => super::commands::queue_build_by_type(input, bus, sounds, &type_id, category, 1),
        }
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;
    use crate::sim::intern::InternedId;

    #[test]
    fn hud_quantity_obeys_limits_and_can_always_stop_an_existing_repeat() {
        use ProductionCategory::*;
        for category in [Infantry, Vehicle, Ship, Aircraft] {
            assert!(accepts_hud_quantity(category, true, false, false, false));
            assert!(!accepts_hud_quantity(category, true, true, false, false));
            assert!(!accepts_hud_quantity(category, true, false, true, false));
            assert!(!accepts_hud_quantity(category, false, false, false, false));
            assert!(accepts_hud_quantity(category, false, true, true, true));
        }
        for category in [Building, Defense] {
            assert!(!accepts_hud_quantity(category, true, false, false, false));
        }
    }

    #[test]
    fn a_previous_worlds_repeat_cannot_produce_units_in_a_fresh_world() {
        let gi = InternedId::from_index(7);
        let interned = |name: &str| (name == "E1").then_some(gi);
        let e1 = vec![("E1".to_string(), ProductionCategory::Infantry, None)];
        let mut input = crate::app::input::state::MatchInputState::new(Default::default());
        assert!(
            input
                .build_repeat_mut()
                .toggle("E1", ProductionCategory::Infantry, None)
        );
        assert_eq!(
            input.build_repeat_mut().due(100, &[], interned, stock_kept),
            e1
        );

        input.reset_targeting_for_new_world();
        assert!(
            input
                .build_repeat_mut()
                .due(1000, &[], interned, stock_kept)
                .is_empty(),
            "a prior match's repeat must not request PRODUCE in the next world"
        );
        assert!(
            input
                .build_repeat_mut()
                .toggle("E1", ProductionCategory::Infantry, None)
        );
        assert_eq!(
            input.build_repeat_mut().due(1000, &[], interned, stock_kept),
            e1,
            "an explicit new-world repeat still works"
        );
    }

    fn stock_kept(_: ProductionCategory, _: Option<&[u64]>) -> usize {
        KEPT_COPIES
    }

    /// A repeat turned on with two factories selected counts only
    /// their copies and keeps one per factory plus one waiting, whatever is
    /// selected later.
    #[test]
    fn a_per_factory_repeat_keeps_its_scope_and_one_copy_per_factory() {
        use crate::sim::production::QueueItemSource;
        let gi = InternedId::from_index(7);
        let interned = |name: &str| (name == "E1").then_some(gi);
        let kept = |_: ProductionCategory, scope: Option<&[u64]>| {
            scope.map_or(KEPT_COPIES, |s| s.len().max(1) + 1)
        };
        let mut repeat = BuildRepeat::default();
        repeat.toggle("E1", ProductionCategory::Infantry, Some(vec![2, 3]));
        let at = |building, state| QueueItemView {
            source: QueueItemSource::Factory(building),
            ..item(gi, state)
        };
        // Two in scope and one at an unselected barracks: one more is due.
        let queue = [
            at(2, BuildQueueState::Building),
            at(3, BuildQueueState::Building),
            at(9, BuildQueueState::Building),
        ];
        assert_eq!(
            repeat.due(1, &queue, interned, kept),
            vec![(
                "E1".to_string(),
                ProductionCategory::Infantry,
                Some(vec![2, 3])
            )]
        );
    }

    fn item(type_id: InternedId, state: BuildQueueState) -> QueueItemView {
        QueueItemView {
            source: crate::sim::production::QueueItemSource::House,
            type_id,
            display_name: String::new(),
            queue_category: ProductionCategory::Infantry,
            state,
            progress: 0,
        }
    }

    #[test]
    fn a_paused_namesake_in_another_factory_does_not_stop_a_repeat() {
        let id = InternedId::from_index(7);
        let mut repeat = BuildRepeat::default();
        assert!(repeat.toggle("Shared", ProductionCategory::Infantry, None));
        assert!(repeat.toggle("Shared", ProductionCategory::Vehicle, None));
        assert_eq!(
            repeat.due(
                12,
                &[item(id, BuildQueueState::Paused)],
                |_| Some(id),
                stock_kept
            ),
            vec![("Shared".to_owned(), ProductionCategory::Vehicle, None)]
        );
        assert!(repeat.stop("Shared", ProductionCategory::Vehicle));
        assert!(repeat.is_repeating("Shared", ProductionCategory::Infantry));
    }

    #[test]
    fn keeps_two_copies_and_waits_for_the_issued_one() {
        let gi = InternedId::from_index(7);
        let interned = |name: &str| (name == "E1").then_some(gi);
        let mut repeat = BuildRepeat::default();
        assert!(repeat.toggle("E1", ProductionCategory::Infantry, None));
        let due = |repeat: &mut BuildRepeat, tick, queue: &[QueueItemView]| {
            repeat.due(tick, queue, interned, stock_kept)
        };
        let e1 = vec![("E1".to_string(), ProductionCategory::Infantry, None)];

        // Idle strip: one copy now, then nothing until it arrives.
        assert_eq!(due(&mut repeat, 10, &[]), e1);
        assert!(due(&mut repeat, 11, &[]).is_empty());
        // It arrived: the second copy follows at once.
        let one = [item(gi, BuildQueueState::Building)];
        assert_eq!(due(&mut repeat, 12, &one), e1);
        let two = [
            item(gi, BuildQueueState::Building),
            item(gi, BuildQueueState::Queued),
        ];
        assert!(due(&mut repeat, 13, &two).is_empty());
        // A refused copy is retried only after RETRY_TICKS.
        assert_eq!(due(&mut repeat, 14, &one), e1);
        assert!(due(&mut repeat, 14 + RETRY_TICKS - 1, &one).is_empty());
        assert_eq!(due(&mut repeat, 14 + RETRY_TICKS, &one), e1);
    }

    #[test]
    fn a_held_build_or_a_stopped_repeat_queues_nothing() {
        let gi = InternedId::from_index(7);
        let interned = |name: &str| (name == "E1").then_some(gi);
        let mut repeat = BuildRepeat::default();
        repeat.toggle("E1", ProductionCategory::Infantry, None);
        let held = [item(gi, BuildQueueState::Paused)];
        assert!(repeat.due(1, &held, interned, stock_kept).is_empty());

        assert!(
            !repeat.toggle("E1", ProductionCategory::Infantry, None),
            "a second Ctrl-click turns it off"
        );
        assert!(repeat.due(2, &[], interned, stock_kept).is_empty());
        repeat.toggle("E1", ProductionCategory::Infantry, None);
        assert!(repeat.stop("E1", ProductionCategory::Infantry));
        assert!(!repeat.is_repeating("E1", ProductionCategory::Infantry));
    }

    #[test]
    fn naval_ship_category_supports_build_repeat() {
        assert!(repeats(ProductionCategory::Ship));
        assert!(accepts_hud_quantity(
            ProductionCategory::Ship,
            true,
            false,
            false,
            false,
        ));
        assert!(!repeats(ProductionCategory::Building));

        let ship = InternedId::from_index(19);
        let mut repeat = BuildRepeat::default();
        assert!(repeat.toggle("DEST", ProductionCategory::Ship, None));
        assert_eq!(
            repeat.due(1, &[], |name| (name == "DEST").then_some(ship), stock_kept),
            vec![("DEST".to_string(), ProductionCategory::Ship, None)]
        );
    }
}
