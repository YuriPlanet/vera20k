// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Optional, read-only AI decision observations for headless analysis.
//!
//! Recording is enable-only through a thread-local observer. With no capture
//! active every recording call returns without touching simulation state,
//! RNG streams, timers, saves or state hashes: a match with an observer open
//! hashes and replays exactly as the same match without one. The headless
//! runner opens a capture for one match, sets the tick before each frame and
//! drains the events after it.
//!
//! Reason codes are short, stable lowercase identifiers (`domain.code`) with
//! a subject interned id where one applies and three signed detail numbers.
//! [`record_transition`] emits only when a house's decision outcome changes,
//! so per-frame chooser entry points do not flood the event log.

use std::cell::RefCell;
use std::collections::HashMap;

use crate::sim::intern::InternedId;

/// A single observed AI decision or its blocking reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AiReasonEvent {
    /// Simulation tick on which the decision ran.
    pub tick: u64,
    /// The computer house that made the decision.
    pub house: InternedId,
    /// Stable grouping of related decisions (`team_creation`, `building`, `production`).
    pub domain: &'static str,
    /// Stable reason code (`roll_above_ratio`, `no_open_plan_node`, ...).
    pub code: &'static str,
    /// Optional interned subject (a TeamType, building or unit type).
    pub subject: Option<InternedId>,
    /// Three signed detail values whose meaning is documented by the code.
    pub a: i64,
    pub b: i64,
    pub c: i64,
    /// True for a transition event emitted only when the outcome changed.
    pub transition: bool,
}

/// Upper bound between two drains, so an unobserved long frame cannot grow
/// memory without limit. The headless runner drains every tick.
const MAX_PENDING_EVENTS: usize = 200_000;

struct Capture {
    tick: u64,
    events: Vec<AiReasonEvent>,
    last: HashMap<(u32, &'static str), (&'static str, Option<u32>, i64)>,
    dropped: u64,
}

impl Capture {
    fn push(&mut self, event: AiReasonEvent) {
        if self.events.len() >= MAX_PENDING_EVENTS {
            self.dropped = self.dropped.saturating_add(1);
            return;
        }
        self.events.push(event);
    }
}

thread_local! {
    static CAPTURE: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

/// Open a fresh capture on the calling thread. Any previous capture is dropped.
pub fn start_capture() {
    CAPTURE.with(|cell| {
        *cell.borrow_mut() = Some(Capture {
            tick: 0,
            events: Vec::new(),
            last: HashMap::new(),
            dropped: 0,
        });
    });
}

/// Set the tick that subsequent events on this thread carry.
pub fn begin_tick(tick: u64) {
    CAPTURE.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut()
            && let Some(capture) = borrowed.as_mut()
        {
            capture.tick = tick;
        }
    });
}

/// Whether a capture is open on the calling thread.
pub fn is_active() -> bool {
    CAPTURE.with(|cell| cell.borrow().is_some())
}

/// Append an event. Does nothing without an active capture.
pub fn record(
    house: InternedId,
    domain: &'static str,
    code: &'static str,
    subject: Option<InternedId>,
    a: i64,
    b: i64,
    c: i64,
) {
    CAPTURE.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut()
            && let Some(capture) = borrowed.as_mut()
        {
            let tick = capture.tick;
            capture.push(AiReasonEvent {
                tick,
                house,
                domain,
                code,
                subject,
                a,
                b,
                c,
                transition: false,
            });
        }
    });
}

/// Append an event only when this house's `(code, subject, a)` in `domain`
/// differs from the last one recorded. A house starts with no remembered
/// outcome, so its first outcome is always emitted.
pub fn record_transition(
    house: InternedId,
    domain: &'static str,
    code: &'static str,
    subject: Option<InternedId>,
    a: i64,
    b: i64,
    c: i64,
) {
    CAPTURE.with(|cell| {
        if let Ok(mut borrowed) = cell.try_borrow_mut()
            && let Some(capture) = borrowed.as_mut()
        {
            let key = (house.index(), domain);
            let state = (code, subject.map(InternedId::index), a);
            if capture.last.get(&key) == Some(&state) {
                return;
            }
            capture.last.insert(key, state);
            let tick = capture.tick;
            capture.push(AiReasonEvent {
                tick,
                house,
                domain,
                code,
                subject,
                a,
                b,
                c,
                transition: true,
            });
        }
    });
}

/// Drain events recorded since the previous call.
pub fn drain_events() -> Vec<AiReasonEvent> {
    CAPTURE.with(|cell| {
        cell.try_borrow_mut()
            .ok()
            .and_then(|mut borrowed| {
                borrowed
                    .as_mut()
                    .map(|capture| std::mem::take(&mut capture.events))
            })
            .unwrap_or_default()
    })
}

/// Events discarded because the pending buffer was full.
pub fn dropped_events() -> u64 {
    CAPTURE.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|borrowed| borrowed.as_ref().map(|capture| capture.dropped))
            .unwrap_or(0)
    })
}

/// Close the capture on this thread, returning pending events and dropped count.
pub fn stop_capture() -> (Vec<AiReasonEvent>, u64) {
    CAPTURE.with(|cell| {
        let Some(mut capture) = cell.borrow_mut().take() else {
            return (Vec::new(), 0);
        };
        (std::mem::take(&mut capture.events), capture.dropped)
    })
}

#[cfg(all(test, tests_sim_base))]
mod tests {
    use super::*;

    fn house(index: u32) -> InternedId {
        InternedId::from_index(index)
    }

    #[test]
    fn inactive_observer_discards_events() {
        // Tests in one binary share a thread; make sure no capture leaks in.
        let _ = stop_capture();
        record(
            house(1),
            "team_creation",
            "roll_above_ratio",
            None,
            99,
            50,
            0,
        );
        assert!(drain_events().is_empty());
        assert!(!is_active());
    }

    #[test]
    fn capture_records_tick_and_bounded_transitions() {
        start_capture();
        begin_tick(7);
        let subject = house(42);
        record_transition(house(1), "building", "no_construction_yard", None, 0, 0, 0);
        // Same outcome repeats on later frames and ticks: not emitted again.
        begin_tick(8);
        record_transition(house(1), "building", "no_construction_yard", None, 0, 0, 0);
        // A changed outcome (different code, subject or detail) is emitted.
        record_transition(
            house(1),
            "building",
            "building_selected",
            Some(subject),
            3,
            0,
            0,
        );
        record_transition(
            house(1),
            "building",
            "building_selected",
            Some(subject),
            4,
            0,
            0,
        );
        // Another house has its own transition state.
        record_transition(house(2), "building", "no_construction_yard", None, 0, 0, 0);
        begin_tick(9);
        record(
            house(1),
            "team_creation",
            "team_created",
            Some(subject),
            1,
            0,
            0,
        );

        let events = drain_events();
        assert_eq!(events.len(), 5);
        assert_eq!(
            (events[0].tick, events[0].code, events[0].transition),
            (7, "no_construction_yard", true)
        );
        assert_eq!(
            (events[1].tick, events[1].code, events[1].a),
            (8, "building_selected", 3)
        );
        assert_eq!((events[2].tick, events[2].a), (8, 4));
        assert_eq!((events[3].tick, events[3].house), (8, house(2)));
        assert_eq!((events[4].tick, events[4].subject), (9, Some(subject)));
        assert!(!events[4].transition);

        let (rest, dropped) = stop_capture();
        assert!(rest.is_empty());
        assert_eq!(dropped, 0);
        assert!(!is_active());
    }
}
