//! Where HD art's sprite frames lie on its pages (`hd_art::ShpHd`).
//!
//! VERA-only presentation (docs/en/hd-art.md). A long match draws more frames
//! than the pages hold. The frames lie on shelves, rows of frames about as
//! tall as each other, and frames that nothing has drawn for a while
//! ([`KEEP_MS`]) give their room to others when it is needed: units, effects
//! and states of buildings seen earlier. Drawn again, those are read again.

use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};

/// Clear pixels round every frame.
const GAP: u32 = 1;

/// How long a frame that nothing draws keeps its room, in milliseconds: longer
/// than an animation's loop, which would else push out its own frames.
const KEEP_MS: u64 = 10_000;

/// Shelves are a multiple of this high, so that an emptied one suits more
/// frames.
const STEP: u32 = 8;

/// A frame on a shelf.
struct Slot {
    /// Its place in [`Shelves::drawn`].
    number: usize,
    x: u32,
    width: u32,
}

/// One row of a page, with its frames from the left.
struct Shelf {
    top: u32,
    height: u32,
    slots: Vec<Slot>,
}

/// Room that undrawn frames leave.
enum Room {
    /// In the place of neighbours on one shelf, from `x`.
    Row {
        page: usize,
        shelf: usize,
        slots: Range<usize>,
        x: u32,
    },
    /// In the place of whole neighbouring shelves.
    Rows { page: usize, shelves: Range<usize> },
}

/// A frame's place ([`Shelves::place`]).
#[derive(Debug)]
pub struct Place {
    /// Its page; one past the last asks for a new page.
    pub page: usize,
    pub origin: [u32; 2],
    /// Its number, for [`Shelves::mark`]: its own until it gives its room up.
    pub slot: usize,
    /// The numbers of the frames that gave up their room for it.
    pub emptied: Vec<usize>,
}

/// The shelves of some pages of one size.
pub struct Shelves {
    side: u32,
    /// Each page's, from the top down.
    pages: Vec<Vec<Shelf>>,
    /// When each frame was drawn last, by its number.
    drawn: Vec<AtomicU64>,
    /// Numbers no frame has.
    free: Vec<usize>,
}

impl Shelves {
    /// No pages yet; each will be `side` pixels square.
    pub fn new(side: u32) -> Self {
        Self {
            side,
            pages: Vec::new(),
            drawn: Vec::new(),
            free: Vec::new(),
        }
    }

    /// The frame `slot` is drawn `now` (milliseconds of the caller's clock).
    pub fn mark(&self, slot: usize, now: u64) {
        if let Some(drawn) = self.drawn.get(slot) {
            drawn.store(now, Ordering::Relaxed);
        }
    }

    /// Room for a frame of `size` pixels, on at most `most_pages` pages: on a
    /// shelf about its height, a new shelf, a new page, or in the place of
    /// frames not drawn for a while. None when there is none, for now.
    pub fn place(&mut self, size: [u32; 2], now: u64, most_pages: usize) -> Option<Place> {
        let [width, height] = size;
        if size
            .iter()
            .any(|&side| side == 0 || side + 2 * GAP > self.side)
        {
            return None;
        }
        // A much taller shelf only once nothing else has room.
        let snug = height + height / 4 + STEP;
        for tallest in [snug, self.side] {
            if let Some((page, shelf, slot, x)) = self.gap(size, tallest) {
                return Some(self.put(page, shelf, slot, [x, width], now, Vec::new()));
            }
            let shelf = (0..self.pages.len())
                .find_map(|page| Some((page, self.add_shelf(page, height)?)))
                .or_else(|| {
                    (self.pages.len() < most_pages).then(|| self.pages.push(Vec::new()))?;
                    let page = self.pages.len() - 1;
                    Some((page, self.add_shelf(page, height)?))
                });
            if let Some((page, shelf)) = shelf {
                return Some(self.put(page, shelf, 0, [GAP, width], now, Vec::new()));
            }
            match self.longest_undrawn(size, tallest, now) {
                Some(Room::Row {
                    page,
                    shelf,
                    slots,
                    x,
                }) => {
                    let slot = slots.start;
                    let emptied = self.pages[page][shelf].slots.drain(slots);
                    let emptied = emptied.map(|slot| slot.number).collect();
                    return Some(self.put(page, shelf, slot, [x, width], now, emptied));
                }
                Some(Room::Rows { page, shelves }) => {
                    let shelf = shelves.start;
                    let emptied = self.clear(page, shelves, height);
                    return Some(self.put(page, shelf, 0, [GAP, width], now, emptied));
                }
                None => {}
            }
        }
        None
    }

    /// The first free room for a frame of `size` on the lowest shelf that has
    /// any, `tallest` at most: page, shelf, the slot it goes before and its x.
    fn gap(&self, [width, height]: [u32; 2], tallest: u32) -> Option<(usize, usize, usize, u32)> {
        let mut best: Option<(u32, (usize, usize, usize, u32))> = None;
        for (page, shelves) in self.pages.iter().enumerate() {
            for (at, shelf) in shelves.iter().enumerate() {
                if !(height..=tallest).contains(&shelf.height)
                    || best.is_some_and(|(lowest, _)| lowest <= shelf.height)
                {
                    continue;
                }
                let mut x = GAP;
                let mut before = shelf.slots.len();
                for (index, slot) in shelf.slots.iter().enumerate() {
                    if x + width + GAP <= slot.x {
                        before = index;
                        break;
                    }
                    x = slot.x + slot.width + GAP;
                }
                if x + width + GAP <= self.side {
                    best = Some((shelf.height, (page, at, before, x)));
                }
            }
        }
        best.map(|(_, room)| room)
    }

    /// A new shelf under the last one of `page`, for a frame `height` high.
    fn add_shelf(&mut self, page: usize, height: u32) -> Option<usize> {
        let shelves = &mut self.pages[page];
        let top = shelves
            .last()
            .map_or(GAP, |last| last.top + last.height + GAP);
        let room = self.side.checked_sub(top + GAP)?;
        if room < height {
            return None;
        }
        shelves.push(Shelf {
            top,
            height: height.next_multiple_of(STEP).min(room),
            slots: Vec::new(),
        });
        Some(shelves.len() - 1)
    }

    /// When the frame `slot` was drawn last, unless within [`KEEP_MS`].
    fn undrawn_since(&self, slot: &Slot, now: u64) -> Option<u64> {
        let drawn = self.drawn[slot.number].load(Ordering::Relaxed);
        (now.saturating_sub(drawn) >= KEEP_MS).then_some(drawn)
    }

    /// The room for a frame of `size` that nothing has been drawn from for the
    /// longest time, and nothing within [`KEEP_MS`]: neighbours on a shelf
    /// `tallest` high at most, or neighbouring shelves.
    fn longest_undrawn(&self, [width, height]: [u32; 2], tallest: u32, now: u64) -> Option<Room> {
        let mut best: Option<((u64, u32), Room)> = None;
        let mut offer = |key: (u64, u32), room: Room| {
            if best.as_ref().is_none_or(|(least, _)| key < *least) {
                best = Some((key, room));
            }
        };
        for (page, shelves) in self.pages.iter().enumerate() {
            for (at, shelf) in shelves.iter().enumerate() {
                if !(height..=tallest).contains(&shelf.height) {
                    continue;
                }
                let slots = &shelf.slots;
                for first in 0..slots.len() {
                    // Free room on either side counts.
                    let x = first
                        .checked_sub(1)
                        .map_or(GAP, |left| slots[left].x + slots[left].width + GAP);
                    let mut last_drawn = 0;
                    for (last, slot) in slots.iter().enumerate().skip(first) {
                        let Some(drawn) = self.undrawn_since(slot, now) else {
                            break;
                        };
                        last_drawn = last_drawn.max(drawn);
                        let end = slots.get(last + 1).map_or(self.side, |right| right.x);
                        if x + width + GAP <= end {
                            let slots = first..last + 1;
                            let shelf = at;
                            offer(
                                (last_drawn, end - x),
                                Room::Row {
                                    page,
                                    shelf,
                                    slots,
                                    x,
                                },
                            );
                            break;
                        }
                    }
                }
            }
            for first in 0..shelves.len() {
                let mut last_drawn = 0;
                for (last, shelf) in shelves.iter().enumerate().skip(first) {
                    let drawn = shelf.slots.iter().try_fold(0, |latest, slot| {
                        Some(self.undrawn_since(slot, now)?.max(latest))
                    });
                    let Some(drawn) = drawn else {
                        break;
                    };
                    last_drawn = last_drawn.max(drawn);
                    let room = shelf.top + shelf.height - shelves[first].top;
                    if room >= height {
                        let shelves = first..last + 1;
                        offer((last_drawn, room * self.side), Room::Rows { page, shelves });
                        break;
                    }
                }
            }
        }
        best.map(|(_, room)| room)
    }

    /// Make shelves `run` of `page` an empty one for a frame `height` high, and
    /// another of what is left. Returns the numbers of their frames.
    fn clear(&mut self, page: usize, run: Range<usize>, height: u32) -> Vec<usize> {
        let old = &self.pages[page][run.clone()];
        let top = old[0].top;
        let room = old[old.len() - 1].top + old[old.len() - 1].height - top;
        let emptied = old
            .iter()
            .flat_map(|shelf| &shelf.slots)
            .map(|slot| slot.number)
            .collect();
        let empty = |top, height| Shelf {
            top,
            height,
            slots: Vec::new(),
        };
        let tall = height.next_multiple_of(STEP).min(room);
        let made = if room - tall >= GAP + STEP {
            vec![empty(top, tall), empty(top + tall + GAP, room - tall - GAP)]
        } else {
            vec![empty(top, room)]
        };
        self.pages[page].splice(run, made);
        emptied
    }

    fn put(
        &mut self,
        page: usize,
        shelf: usize,
        slot: usize,
        [x, width]: [u32; 2],
        now: u64,
        emptied: Vec<usize>,
    ) -> Place {
        let number = self.free.pop().unwrap_or_else(|| {
            self.drawn.push(AtomicU64::new(0));
            self.drawn.len() - 1
        });
        self.mark(number, now);
        self.free.extend_from_slice(&emptied);
        let shelf = &mut self.pages[page][shelf];
        shelf.slots.insert(slot, Slot { number, x, width });
        Place {
            page,
            origin: [x, shelf.top],
            slot: number,
            emptied,
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    struct Frame {
        slot: usize,
        page: usize,
        origin: [u32; 2],
        size: [u32; 2],
        /// Drawn all along.
        kept: bool,
        placed: u64,
    }

    /// Two thousand frames of every size through two small pages, a few of them
    /// drawn all along: no frame there overlaps or touches another or the
    /// page's rim, only frames that nothing draws give up their room, and there
    /// is nearly always some.
    #[test]
    fn frames_never_touch_and_only_undrawn_ones_go() {
        const SIDE: u32 = 256;
        let mut shelves = Shelves::new(SIDE);
        let mut here: Vec<Frame> = Vec::new();
        let mut seed = 0x9e37_79b9u32;
        let mut upto = |most: u32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            1 + seed % most
        };
        let (mut emptied, mut turned_away) = (0, 0);
        for step in 0..2000u64 {
            // Some 25 new frames in the time an undrawn one keeps its room.
            let now = 1 + step * 400;
            for frame in here.iter().filter(|frame| frame.kept) {
                shelves.mark(frame.slot, now);
            }
            let size = [upto(60), upto(90)];
            let Some(place) = shelves.place(size, now, 2) else {
                turned_away += 1;
                continue;
            };
            assert!(place.page < 2);
            emptied += place.emptied.len();
            here.retain(|frame| {
                let gone = place.emptied.contains(&frame.slot);
                assert!(!gone || (!frame.kept && now - frame.placed >= KEEP_MS));
                !gone
            });
            for frame in here.iter().filter(|frame| frame.page == place.page) {
                assert_ne!(frame.slot, place.slot);
                let apart = (0..2).any(|axis| {
                    frame.origin[axis] + frame.size[axis] + GAP <= place.origin[axis]
                        || place.origin[axis] + size[axis] + GAP <= frame.origin[axis]
                });
                assert!(apart, "{place:?} on {:?} {:?}", frame.origin, frame.size);
            }
            for axis in 0..2 {
                assert!(place.origin[axis] >= GAP);
                assert!(place.origin[axis] + size[axis] + GAP <= SIDE);
            }
            here.push(Frame {
                slot: place.slot,
                page: place.page,
                origin: place.origin,
                size,
                kept: step % 200 == 0,
                placed: now,
            });
        }
        assert!(emptied > 1500, "frames that gave up their room: {emptied}");
        assert!(turned_away < 40, "turned away: {turned_away}");
        let kept = here.iter().filter(|frame| frame.kept).count();
        assert!(kept >= 9, "drawn all along: {kept}");
    }

    /// While everything is being drawn nothing goes, and a frame finds room
    /// once something no longer is.
    #[test]
    fn a_full_page_waits_until_something_is_no_longer_drawn() {
        let mut shelves = Shelves::new(64);
        let first = shelves.place([60, 30], 1, 1).unwrap();
        let second = shelves.place([60, 24], 1, 1).unwrap();
        for now in [2, KEEP_MS, KEEP_MS + 5] {
            shelves.mark(first.slot, now);
            shelves.mark(second.slot, now);
            assert!(shelves.place([60, 20], now, 1).is_none());
        }
        let later = 2 * KEEP_MS + 6;
        shelves.mark(second.slot, later);
        let third = shelves.place([60, 20], later, 1).unwrap();
        assert_eq!(
            (third.origin, third.emptied),
            (first.origin, vec![first.slot])
        );
        assert!(
            shelves.place([80, 8], later, 1).is_none(),
            "wider than a page"
        );
    }
}
