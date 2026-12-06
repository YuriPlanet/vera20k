// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only

//! A set of a few ids, kept in place up to `N` and in a list of its own
//! beyond, for indexes whose entries mostly hold one or two: an object named
//! by its own team and the few that attack it, or by the few units aiming at
//! it. Unordered: a reader that needs an order sorts what it reads.

/// Up to `N` ids in place, more in a list of their own. Holds each id at most
/// once when its writer adds only ids it does not hold. Two sets of the same
/// ids can keep them in different places, so it has no equality.
#[derive(Debug, Clone)]
pub(crate) struct SmallIds<const N: usize> {
    inline: [u64; N],
    /// How many of `inline` are held.
    len: u8,
    /// The ids beyond the first `N`, allocated only once there are some.
    more: Vec<u64>,
}

impl<const N: usize> Default for SmallIds<N> {
    fn default() -> Self {
        const { assert!(N > 0 && N <= u8::MAX as usize) };
        Self {
            inline: [0; N],
            len: 0,
            more: Vec::new(),
        }
    }
}

impl<const N: usize> SmallIds<N> {
    /// Add `id`, which the set must not hold.
    pub(crate) fn add(&mut self, id: u64) {
        debug_assert!(!self.contains(id), "id {id} is held already");
        match self.inline.get_mut(usize::from(self.len)) {
            Some(place) => {
                *place = id;
                self.len += 1;
            }
            None => self.more.push(id),
        }
    }

    /// Take `id` out, answering whether the set held it.
    pub(crate) fn remove(&mut self, id: u64) -> bool {
        let len = usize::from(self.len);
        if let Some(place) = self.inline[..len].iter().position(|&held| held == id) {
            // The list's last id fills the place, so the list is the first
            // to empty and the ids in place stay full while it has any.
            self.inline[place] = match self.more.pop() {
                Some(last) => last,
                None => {
                    self.len -= 1;
                    self.inline[len - 1]
                }
            };
            return true;
        }
        match self.more.iter().position(|&held| held == id) {
            Some(place) => {
                self.more.swap_remove(place);
                true
            }
            None => false,
        }
    }

    pub(crate) fn contains(&self, id: u64) -> bool {
        self.iter().any(|held| held == id)
    }

    /// The list holds ids only while every place in line does.
    pub(crate) fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The ids held, in no particular order.
    pub(crate) fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        self.inline[..usize::from(self.len)]
            .iter()
            .chain(&self.more)
            .copied()
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::SmallIds;

    fn sorted<const N: usize>(ids: &SmallIds<N>) -> Vec<u64> {
        let mut ids: Vec<u64> = ids.iter().collect();
        ids.sort_unstable();
        ids
    }

    /// Ids beyond the places in line go to the list, a removal anywhere
    /// keeps the rest, and the set reads empty only once every id left.
    #[test]
    fn holds_what_was_added_and_not_removed() {
        let mut ids = SmallIds::<2>::default();
        assert!(ids.is_empty());
        for id in [5, 3, 9, 7] {
            ids.add(id);
        }
        assert_eq!(sorted(&ids), vec![3, 5, 7, 9]);
        assert!(!ids.remove(4));
        assert!(ids.remove(3));
        assert_eq!(sorted(&ids), vec![5, 7, 9]);
        assert!(ids.remove(9));
        assert!(ids.contains(5) && ids.contains(7) && !ids.contains(9));
        assert!(ids.remove(5));
        assert!(ids.remove(7));
        assert!(ids.is_empty() && ids.iter().next().is_none());
        assert!(!ids.remove(7));
        ids.add(1);
        assert_eq!(sorted(&ids), vec![1]);
    }

    /// Against a sorted list: any order of adds and removes leaves the same
    /// ids.
    #[test]
    fn matches_a_plain_set_under_mixed_adds_and_removes() {
        let mut ids = SmallIds::<3>::default();
        let mut plain: Vec<u64> = Vec::new();
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        for _ in 0..2000 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let id = state % 12;
            if plain.contains(&id) {
                assert!(ids.remove(id));
                plain.retain(|&held| held != id);
            } else {
                ids.add(id);
                plain.push(id);
            }
            plain.sort_unstable();
            assert_eq!(sorted(&ids), plain);
            assert_eq!(ids.is_empty(), plain.is_empty());
        }
    }
}
