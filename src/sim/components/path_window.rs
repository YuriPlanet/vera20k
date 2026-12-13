// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Movement keeps the current route next to the destination and timers.
//! Keep consumed words for saves and checksums. Sessions with a longer
//! history can still replay it and switch back on the next installation.

use super::FIND_PATH_WINDOW_WORDS;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

type Cell = (i16, i16);
const END: u8 = u8::MAX;
// A terminal stop can write one more word after a full window.
const CAPACITY: usize = FIND_PATH_WINDOW_WORDS + 1;
const ANCHORED: u8 = 128;
const HAS_END: u8 = 64;
const LENGTH: u8 = HAS_END - 1;
const _: () = assert!(CAPACITY <= LENGTH as usize && size_of::<FootPathQueue>() <= 32);

/// The complete replay window, including consumed directions.
#[derive(Clone)]
pub struct FootPathQueue(Storage);

#[derive(Clone)]
#[repr(u8)]
enum Storage {
    Window {
        cursor: u8,
        flags: u8,
        words: [u8; CAPACITY],
        cell: Cell,
    },
    Extended(Box<Record<Vec<u8>>>),
}

// Only the three logical fields belong on the wire and in the hash.
// Borrow the words when writing, including any suffix past a terminator.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename = "FootPathQueue")]
struct Record<T> {
    #[serde(default)]
    directions: T,
    #[serde(default)]
    cursor: u16,
    #[serde(default)]
    reference_cell: Option<Cell>,
}

impl Default for FootPathQueue {
    fn default() -> Self {
        Self::window([0; CAPACITY], 0, 0, None)
    }
}
impl PartialEq for FootPathQueue {
    fn eq(&self, other: &Self) -> bool {
        self.record() == other.record()
    }
}
impl Eq for FootPathQueue {}
impl Hash for FootPathQueue {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.record().hash(state);
    }
}
impl std::fmt::Debug for FootPathQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FootPathQueue")
            .field("directions", &self.words())
            .field("cursor", &self.cursor())
            .field("reference_cell", &self.reference_cell())
            .finish()
    }
}
impl Serialize for FootPathQueue {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.record().serialize(s)
    }
}
impl<'de> Deserialize<'de> for FootPathQueue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Record::<Vec<u8>>::deserialize(d).map(Self::restore)
    }
}

impl FootPathQueue {
    fn window(words: [u8; CAPACITY], len: usize, cursor: u8, reference: Option<Cell>) -> Self {
        let mut flags = len as u8;
        if reference.is_some() {
            flags |= ANCHORED;
        }
        if words[..len].contains(&END) {
            flags |= HAS_END;
        }
        Self(Storage::Window {
            cursor,
            flags,
            words,
            cell: reference.unwrap_or_default(),
        })
    }
    fn restore(record: Record<Vec<u8>>) -> Self {
        if record.directions.len() <= CAPACITY
            && let Ok(cursor) = u8::try_from(record.cursor)
        {
            let mut words = [0; CAPACITY];
            let n = record.directions.len();
            words[..n].copy_from_slice(&record.directions);
            Self::window(words, n, cursor, record.reference_cell)
        } else {
            Self(Storage::Extended(Box::new(record)))
        }
    }
    fn record(&self) -> Record<&[u8]> {
        Record {
            directions: self.words(),
            cursor: self.cursor(),
            reference_cell: self.reference_cell(),
        }
    }
    fn extend(&mut self) -> &mut Record<Vec<u8>> {
        if let Storage::Window { .. } = self.0 {
            self.0 = Storage::Extended(Box::new(Record {
                directions: self.words().to_vec(),
                cursor: self.cursor(),
                reference_cell: self.reference_cell(),
            }));
        }
        let Storage::Extended(extra) = &mut self.0 else {
            unreachable!()
        };
        extra
    }
    #[inline]
    fn words(&self) -> &[u8] {
        match &self.0 {
            Storage::Window { words, flags, .. } => &words[..usize::from(flags & LENGTH)],
            Storage::Extended(r) => &r.directions,
        }
    }

    #[inline]
    pub fn cursor(&self) -> u16 {
        match &self.0 {
            Storage::Window { cursor, .. } => u16::from(*cursor),
            Storage::Extended(r) => r.cursor,
        }
    }

    pub fn reference_cell(&self) -> Option<Cell> {
        match &self.0 {
            Storage::Window { flags, cell, .. } => (*flags & ANCHORED != 0).then_some(*cell),
            Storage::Extended(r) => r.reference_cell,
        }
    }

    pub fn rebase(&mut self, reference_cell: Cell) {
        match &mut self.0 {
            Storage::Window { flags, cell, .. } => {
                *flags |= ANCHORED;
                *cell = reference_cell;
            }
            Storage::Extended(r) => r.reference_cell = Some(reference_cell),
        }
    }

    /// The caller sets the reference separately after follower callbacks.
    /// A train can keep its current head as the first of the new words.
    pub fn install_directions(&mut self, directions: &[i32], retain_head: bool) {
        let keep = usize::from(retain_head);
        let count = directions.len().min(FIND_PATH_WINDOW_WORDS - keep);
        let mut words = [0; CAPACITY];
        if retain_head {
            words[0] = self.first_direction().unwrap_or(END);
        }
        for (out, &d) in words[keep..keep + count].iter_mut().zip(directions) {
            *out = d as u8;
        }
        *self = Self::window(words, keep + count, 0, self.reference_cell());
    }

    pub fn terminate_at(&mut self, slot: usize) {
        match &mut self.0 {
            Storage::Window { words, flags, .. } => {
                if slot < usize::from(*flags & LENGTH) {
                    words[slot] = END;
                    *flags |= HAS_END;
                }
            }
            Storage::Extended(r) => {
                if let Some(word) = r.directions.get_mut(slot) {
                    *word = END;
                }
            }
        }
    }

    /// Termination at an exhausted head grows the history by one word.
    pub fn clear_live_head(&mut self) {
        let at = usize::from(self.cursor()).min(self.words().len());
        if at < self.words().len() {
            self.terminate_at(at);
        } else if at < CAPACITY
            && let Storage::Window { words, flags, .. } = &mut self.0
        {
            *flags = (*flags + 1) | HAS_END;
            words[at] = END;
        } else {
            self.extend().directions.push(END);
        }
    }

    pub fn exhaust(&mut self) {
        self.consume(usize::MAX);
    }

    pub fn accept(&mut self, endpoint: Cell, consumed_directions: usize) {
        self.rebase(endpoint);
        self.consume(consumed_directions);
    }

    /// Chained steps and tubes advance the cursor without moving the anchor.
    #[inline]
    pub fn consume(&mut self, count: usize) {
        match &mut self.0 {
            Storage::Window { flags, cursor, .. } => {
                *cursor = usize::from(*cursor)
                    .saturating_add(count)
                    .min(usize::from(*flags & LENGTH)) as u8;
            }
            Storage::Extended(r) => {
                r.cursor = usize::from(r.cursor)
                    .saturating_add(count)
                    .min(r.directions.len())
                    .min(u16::MAX as usize) as u16;
            }
        }
    }
    #[inline]
    pub fn first_direction(&self) -> Option<u8> {
        self.words()
            .get(usize::from(self.cursor()))
            .copied()
            .filter(|&word| word != END)
    }
    #[inline]
    pub fn remaining_directions(&self) -> &[u8] {
        let (words, cursor, scan) = match &self.0 {
            Storage::Window {
                words,
                flags,
                cursor,
                ..
            } => (
                &words[..usize::from(*flags & LENGTH)],
                usize::from(*cursor),
                *flags & HAS_END != 0,
            ),
            Storage::Extended(r) => (r.directions.as_slice(), usize::from(r.cursor), true),
        };
        let suffix = &words[cursor.min(words.len())..];
        if scan && let Some(n) = suffix.iter().position(|&word| word == END) {
            &suffix[..n]
        } else {
            suffix
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn directions(&self) -> &[u8] {
        self.words()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cursor_for_test(&mut self, value: u16) {
        if let Storage::Window { cursor, .. } = &mut self.0
            && let Ok(byte) = u8::try_from(value)
        {
            *cursor = byte;
        } else {
            self.extend().cursor = value;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_reference_cell_for_test(&mut self, value: Option<Cell>) {
        if let Some(cell) = value {
            self.rebase(cell);
        } else {
            match &mut self.0 {
                Storage::Window { flags, .. } => *flags &= !ANCHORED,
                Storage::Extended(r) => r.reference_cell = None,
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_direction_for_test(&mut self, slot: usize, direction: u8) {
        if let Some(word) = self.extend().directions.get_mut(slot) {
            *word = direction;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_directions_for_test(&mut self, directions: Vec<u8>) {
        *self = Self::for_test(directions, self.cursor(), self.reference_cell());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(directions: Vec<u8>, cursor: u16, reference_cell: Option<Cell>) -> Self {
        Self::restore(Record {
            directions,
            cursor,
            reference_cell,
        })
    }
}
#[cfg(all(test, tests_sim_world))]
mod tests {
    use super::*;
    use crate::util::save_codec;

    #[derive(Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename = "FootPathQueue")]
    struct Previous {
        directions: Vec<u8>,
        cursor: u16,
        reference_cell: Option<Cell>,
    }

    fn digest(v: &impl Hash) -> u64 {
        let mut h = std::hash::DefaultHasher::new();
        v.hash(&mut h);
        h.finish()
    }

    fn verify(q: &FootPathQueue, old: &Previous) {
        let start = usize::from(old.cursor).min(old.directions.len());
        let suffix = &old.directions[start..];
        let remaining = &suffix[..suffix
            .iter()
            .position(|&x| x == END)
            .unwrap_or(suffix.len())];
        assert_eq!(q.directions(), old.directions);
        assert_eq!(q.cursor(), old.cursor);
        assert_eq!(q.reference_cell(), old.reference_cell);
        assert_eq!(q.remaining_directions(), remaining);
        assert_eq!(q.first_direction(), remaining.first().copied());
        assert_eq!(digest(q), digest(old));
        let bytes = save_codec::serialize(old).unwrap();
        assert_eq!(save_codec::serialize(q).unwrap(), bytes);
        let back: FootPathQueue = save_codec::deserialize(&bytes).unwrap();
        assert_eq!(q, &back);
        assert_eq!(
            serde_json::to_string(q).unwrap(),
            serde_json::to_string(old).unwrap()
        );
    }

    #[test]
    fn loaded_history_and_cursor_keep_their_bytes_across_storage_changes() {
        for n in [0, 1, 7, 23, 24, 25, 26, 255, 300] {
            for cursor in [0, 1, 7, 23, 24, 25, 26, 255, 256, u16::MAX] {
                for reference_cell in [None, Some((i16::MIN, i16::MAX))] {
                    let mut old = Previous {
                        directions: (0..n).map(|i| (i % 9) as u8).collect(),
                        cursor,
                        reference_cell,
                    };
                    let mut q: FootPathQueue =
                        save_codec::deserialize(&save_codec::serialize(&old).unwrap()).unwrap();
                    verify(&q, &old);
                    let at = usize::from(cursor).min(n);
                    if at < n {
                        old.directions[at] = END;
                    } else {
                        old.directions.push(END);
                    }
                    q.clear_live_head();
                    verify(&q, &old);
                    q.consume(1);
                    old.cursor = (usize::from(cursor) + 1).min(old.directions.len()) as u16;
                    verify(&q, &old);
                    let retained = old
                        .directions
                        .get(usize::from(old.cursor))
                        .copied()
                        .unwrap_or(END);
                    q.install_directions(&[2; 40], true);
                    old.directions = vec![2; 24];
                    old.directions[0] = retained;
                    old.cursor = 0;
                    verify(&q, &old);
                    assert!(matches!(q.0, Storage::Window { .. }));
                }
            }
        }
        let blank: FootPathQueue = serde_json::from_str("{}").unwrap();
        verify(&blank, &Previous::default());
    }

    #[test]
    fn terminated_and_consumed_words_survive_transport_and_replay() {
        let mut q = FootPathQueue::default();
        q.install_directions(&[1, 8, 2, 7, 4, 0], false);
        q.accept((2, 3), 2);
        q.terminate_at(4);
        let mut old = Previous {
            directions: vec![1, 8, 2, 7, END, 0],
            cursor: 2,
            reference_cell: Some((2, 3)),
        };
        verify(&q, &old);
        q.terminate_at(60);
        q.consume(3);
        old.cursor = 5;
        verify(&q, &old);
        q.exhaust();
        old.cursor = 6;
        verify(&q, &old);
        q.clear_live_head();
        old.directions.push(END);
        verify(&q, &old);
        let mut second = q.clone();
        second.set_direction_for_test(0, 1);
        assert_eq!(q, second);
        assert_eq!(digest(&q), digest(&second));
        q.install_directions(&[0, 4], false);
        assert_eq!(q.remaining_directions(), [0, 4]);
    }
}
