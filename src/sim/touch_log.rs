//! Touch logs: which stored objects were handed out mutably since a reader
//! last looked.
//!
//! A store that routes every `&mut` to its objects through itself notes each
//! hand-out, so a product derived from those objects (the movement pass's
//! blocker plane, the pointer-expiry listener index) re-derives only what was
//! noted instead of walking the world. A log records the hand-out, not a
//! change, so it over-reports, which is harmless. Transient: never saved,
//! never hashed, and no simulation result reads it.
//!
//! A store may also keep a narrower log of the same kind, noted only where
//! one kind of fact is written: the entity and anim stores' look logs, which
//! the presentation's atlas check reads (`Simulation::take_looks`). A reader
//! whose product reads only some objects may narrow its own log to them
//! (`TouchLogs::set_narrow`): the blocker plane, while only buildings are its
//! sources.

/// What a reader takes from a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Touched {
    /// Anything may have changed: rebuild from the store.
    All,
    /// Only these ids (unsorted, repeats possible).
    Ids(Vec<u64>),
}

impl Touched {
    /// Fold a later take into this one, as if both had been one take.
    #[inline]
    pub fn absorb(&mut self, later: Touched) {
        match (&mut *self, later) {
            (Touched::All, _) => {}
            (this, Touched::All) => *this = Touched::All,
            (Touched::Ids(ids), Touched::Ids(more)) => ids.extend(more),
        }
    }
}

/// One reader's log.
#[derive(Debug)]
struct TouchLog {
    ids: Vec<u64>,
    /// Set when ids are not enough: a fresh, cloned or restored store, an
    /// all-object mutable walk, or an overflowed log.
    all: bool,
    /// Set by a reader that derives nothing from the objects its store calls
    /// broad ([`TouchLogs::note_kind`]): their hand-outs are not noted.
    narrow: bool,
    /// For a store that notes by slot ([`TouchLogs::note_kind_at`]): each
    /// slot's last id `ids` took from it and the take that was in, so a
    /// slot's repeated hand-outs of one id are logged once per take. An
    /// insert, a removal or a slot move can log the id again, which readers
    /// take as they took repeats. Slots may move, so an entry speaks only for
    /// its own id.
    logged_at: Vec<(u64, u32)>,
    /// The take the log is filling, from 1; entries of earlier ones are
    /// stale.
    take: u32,
}

impl TouchLog {
    /// A log that reports everything, for a store nothing has been derived
    /// from yet.
    fn everything() -> Self {
        Self {
            ids: Vec::new(),
            all: true,
            narrow: false,
            logged_at: Vec::new(),
            take: 1,
        }
    }

    /// Note that `id` was handed out mutably; `stored` is the store's size.
    /// A broad id is not noted in a narrow log.
    fn note(&mut self, id: u64, broad: bool, stored: usize) {
        if self.all || (broad && self.narrow) || self.ids.last() == Some(&id) {
            return;
        }
        // Nobody is taking the log (nothing moving for a long stretch): stop
        // growing and ask the next reader to rebuild instead.
        if self.ids.len() > stored.saturating_mul(4) + 4096 {
            self.note_all();
            return;
        }
        self.ids.push(id);
    }

    /// [`Self::note`] of `id`, kept in `slot`: an id this take already
    /// logged from that slot is not logged again.
    fn note_at(&mut self, id: u64, slot: usize, broad: bool, stored: usize) {
        if self.all || (broad && self.narrow) || self.ids.last() == Some(&id) {
            return;
        }
        if self.logged_at.get(slot) == Some(&(id, self.take)) {
            return;
        }
        if self.ids.len() > stored.saturating_mul(4) + 4096 {
            self.note_all();
            return;
        }
        self.ids.push(id);
        if self.logged_at.len() <= slot {
            self.logged_at.resize(slot + 1, (0, 0));
        }
        self.logged_at[slot] = (id, self.take);
    }

    /// Note that every object may have changed.
    fn note_all(&mut self) {
        self.ids = Vec::new();
        self.all = true;
    }

    /// Take the log, leaving it empty.
    fn take(&mut self) -> Touched {
        let ids = std::mem::take(&mut self.ids);
        let all = std::mem::replace(&mut self.all, false);
        // A new take, which no entry has logged in yet.
        self.take = self.take.wrapping_add(1);
        if self.take == 0 {
            self.logged_at.clear();
            self.take = 1;
        }
        if all { Touched::All } else { Touched::Ids(ids) }
    }
}

/// A store's touch logs, one per reader, noted together. The store holds it
/// as a field it can derive through: a default, cloned or deserialized copy
/// reports everything (whatever was derived from the original says nothing
/// certain about the copy's future), and two copies compare equal (a log is
/// no simulation state).
#[derive(Debug)]
pub struct TouchLogs<const N: usize> {
    logs: [TouchLog; N],
    /// Every hand-out so far, for test checks that a pass handed nothing out.
    #[cfg(any(test, feature = "test-support"))]
    hand_outs: u64,
}

impl<const N: usize> TouchLogs<N> {
    /// Logs that report everything, for a store nothing has been derived
    /// from yet.
    #[inline]
    pub fn everything() -> Self {
        Self {
            logs: std::array::from_fn(|_| TouchLog::everything()),
            #[cfg(any(test, feature = "test-support"))]
            hand_outs: 0,
        }
    }

    /// Note that `id` was handed out mutably; `stored` is the store's size.
    #[inline]
    pub fn note(&mut self, id: u64, stored: usize) {
        self.note_kind(id, false, stored);
    }

    /// [`Self::note`] where the store knows whether `id` is `broad`: an
    /// object a narrow log's reader derives nothing from
    /// ([`Self::set_narrow`]), so that log leaves it out. The entity store
    /// calls every object but a building broad.
    #[inline]
    pub fn note_kind(&mut self, id: u64, broad: bool, stored: usize) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        for log in &mut self.logs {
            log.note(id, broad, stored);
        }
    }

    /// [`Self::note_kind`] by a store that keeps `id` in `slot`: each log
    /// takes it once until its reader next takes the log, as a repeat tells
    /// the reader nothing more.
    #[inline]
    pub fn note_kind_at(&mut self, id: u64, slot: usize, broad: bool, stored: usize) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        for log in &mut self.logs {
            log.note_at(id, slot, broad, stored);
        }
    }

    /// [`Self::note_kind_at`] for a single reader, when the caller guarantees
    /// no other reader's derived state changes (for example pure movement or
    /// facing commits that never write any pointer-expiry id).
    #[inline]
    pub fn note_reader_kind_at(
        &mut self,
        reader: usize,
        id: u64,
        slot: usize,
        broad: bool,
        stored: usize,
    ) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        self.logs[reader].note_at(id, slot, broad, stored);
    }

    /// Whether reader `reader`'s log leaves out broad ids from now on. Only
    /// a reader whose product reads no broad object may narrow its log, and
    /// it must widen it before deriving from one again: the ids noted while
    /// narrow name no broad object.
    #[inline]
    pub fn set_narrow(&mut self, reader: usize, narrow: bool) {
        self.logs[reader].narrow = narrow;
    }

    /// Note that every object may have changed.
    #[inline]
    pub fn note_all(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.hand_outs += 1;
        }
        for log in &mut self.logs {
            log.note_all();
        }
    }

    /// Take reader `reader`'s log, leaving it empty.
    #[inline]
    pub fn take(&mut self, reader: usize) -> Touched {
        self.logs[reader].take()
    }

    /// How many mutable hand-outs the store has made (test builds only).
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn hand_outs(&self) -> u64 {
        self.hand_outs
    }
}

impl<const N: usize> Default for TouchLogs<N> {
    fn default() -> Self {
        Self::everything()
    }
}

impl<const N: usize> Clone for TouchLogs<N> {
    fn clone(&self) -> Self {
        Self::everything()
    }
}

impl<const N: usize> PartialEq for TouchLogs<N> {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl<const N: usize> Eq for TouchLogs<N> {}

pub use crate::util::debug_checks::live_read_check_enabled;
