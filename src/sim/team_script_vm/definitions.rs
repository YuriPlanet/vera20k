//! TeamType, TaskForce and ScriptType definitions by name, found without a
//! search.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::sim::intern::InternedId;

/// The place of a name without a definition.
const NONE: u32 = u32::MAX;

/// The most places a load makes room for. A saved name id past this many
/// names is a damaged save's: no match interns millions of names. Such a
/// save fails to load instead of taking memory for every id up to it.
const MOST_PLACES: usize = 1 << 22;

/// Definitions by interned name, in name order. Saved, and shown, as the
/// map by name they answer as.
///
/// VERA-only: a team's update and its members' steps ask for its script and
/// TeamType many times a frame, some of them from the movement's parallel
/// pass. So the definitions lie in one array in name order, with each one's
/// place by its name's index beside them, only looked up. Definitions are
/// added at the scenario's start, almost always after the names before them,
/// and never removed; a load builds the places again. The ways to a
/// definition for writing are counted ([`Self::writes`]), which is neither
/// saved nor hashed.
#[derive(Clone)]
pub(super) struct Definitions<T> {
    /// Each name with its definition, in name order.
    entries: Vec<(InternedId, T)>,
    /// By [`InternedId::index`]: the name's place in `entries`, or [`NONE`].
    places: Vec<u32>,
    writes: u64,
}

impl<T> Default for Definitions<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            places: Vec::new(),
            writes: 0,
        }
    }
}

impl<T> Definitions<T> {
    fn place(&self, id: InternedId) -> Option<usize> {
        let place = *self.places.get(id.index() as usize)?;
        (place != NONE).then_some(place as usize)
    }

    pub(super) fn get(&self, id: &InternedId) -> Option<&T> {
        let (name, definition) = &self.entries[self.place(*id)?];
        debug_assert_eq!(name, id, "a definition's place holds another");
        Some(definition)
    }

    pub(super) fn get_mut(&mut self, id: &InternedId) -> Option<&mut T> {
        let place = self.place(*id)?;
        self.writes += 1;
        Some(&mut self.entries[place].1)
    }

    /// The ways to a definition for writing taken so far: while the count
    /// stays the same, every definition does.
    pub(super) fn writes(&self) -> u64 {
        self.writes
    }

    pub(super) fn contains_key(&self, id: &InternedId) -> bool {
        self.place(*id).is_some()
    }

    /// Add `id`'s definition, or replace it.
    pub(super) fn insert(&mut self, id: InternedId, definition: T) -> Option<T> {
        self.writes += 1;
        match self.place(id) {
            Some(place) => Some(std::mem::replace(&mut self.entries[place].1, definition)),
            None => {
                self.add(id, definition);
                None
            }
        }
    }

    /// `id`'s definition, added from `definition` when it has none.
    pub(super) fn get_or_insert_with(
        &mut self,
        id: InternedId,
        definition: impl FnOnce() -> T,
    ) -> &mut T {
        self.writes += 1;
        let place = match self.place(id) {
            Some(place) => place,
            None => self.add(id, definition()),
        };
        &mut self.entries[place].1
    }

    /// Add a definition for `id`, which has none, in name order, and note
    /// the places that moved. Returns its place.
    fn add(&mut self, id: InternedId, definition: T) -> usize {
        let place = match self.entries.last() {
            Some((last, _)) if *last > id => self.entries.partition_point(|(name, _)| *name < id),
            _ => self.entries.len(),
        };
        self.entries.insert(place, (id, definition));
        let index = id.index() as usize;
        if self.places.len() <= index {
            self.places.resize(index + 1, NONE);
        }
        for (moved, (name, _)) in self.entries.iter().enumerate().skip(place) {
            self.places[name.index() as usize] = moved as u32;
        }
        place
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The definitions with their names, in name order.
    pub(super) fn iter(
        &self,
    ) -> impl DoubleEndedIterator<Item = (&InternedId, &T)> + ExactSizeIterator {
        self.entries
            .iter()
            .map(|(name, definition)| (name, definition))
    }

    /// The definitions in name order.
    pub(super) fn values(&self) -> impl DoubleEndedIterator<Item = &T> + ExactSizeIterator {
        self.entries.iter().map(|(_, definition)| definition)
    }
}

impl<T> std::ops::Index<&InternedId> for Definitions<T> {
    type Output = T;

    fn index(&self, id: &InternedId) -> &T {
        self.get(id).expect("the name has a definition")
    }
}

impl<T: fmt::Debug> fmt::Debug for Definitions<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<T: Serialize> Serialize for Definitions<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Definitions<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = BTreeMap::<InternedId, T>::deserialize(deserializer)?;
        let mut definitions = Self::default();
        if let Some((last, _)) = map.last_key_value() {
            let places = (last.index() as usize)
                .checked_add(1)
                .filter(|&places| places <= MOST_PLACES)
                .ok_or_else(|| {
                    <D::Error as serde::de::Error>::custom(format_args!(
                        "a definition's name id {} is past any match's names",
                        last.index()
                    ))
                })?;
            definitions.places = vec![NONE; places];
        }
        for (place, (id, definition)) in map.into_iter().enumerate() {
            definitions.places[id.index() as usize] = place as u32;
            definitions.entries.push((id, definition));
        }
        Ok(definitions)
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;

    fn id(index: u32) -> InternedId {
        InternedId::from_index(index)
    }

    /// The definitions answer as the map by name they are saved as: in name
    /// order whatever order the names came in, through a replacement, a
    /// find-or-add and a save, and each name finds its own.
    #[test]
    fn definitions_answer_as_the_map_they_are_saved_as() {
        let mut definitions = Definitions::default();
        let mut map = BTreeMap::new();
        for (index, value) in [(7, 70), (3, 30), (12, 120), (5, 50), (40, 400), (1, 10)] {
            assert!(definitions.insert(id(index), value).is_none());
            map.insert(id(index), value);
        }
        assert_eq!(definitions.insert(id(5), 55), Some(50));
        map.insert(id(5), 55);
        *definitions.get_or_insert_with(id(12), || unreachable!("12 is defined")) += 1;
        *map.get_mut(&id(12)).unwrap() += 1;
        assert_eq!(*definitions.get_or_insert_with(id(2), || 20), 20);
        map.insert(id(2), 20);
        *definitions.get_mut(&id(40)).unwrap() += 1;
        *map.get_mut(&id(40)).unwrap() += 1;

        let walked: Vec<_> = definitions
            .iter()
            .map(|(&name, &value)| (name, value))
            .collect();
        assert_eq!(
            walked,
            map.iter()
                .map(|(&name, &value)| (name, value))
                .collect::<Vec<_>>()
        );
        assert_eq!(definitions.len(), map.len());
        for index in 0..45 {
            assert_eq!(
                definitions.get(&id(index)),
                map.get(&id(index)),
                "name {index}"
            );
            assert_eq!(
                definitions.contains_key(&id(index)),
                map.contains_key(&id(index))
            );
        }
        assert_eq!(definitions[&id(3)], 30);
        assert_eq!(format!("{definitions:?}"), format!("{map:?}"));

        let saved = serde_json::to_string(&definitions).unwrap();
        assert_eq!(saved, serde_json::to_string(&map).unwrap());
        let loaded: Definitions<i32> = serde_json::from_str(&saved).unwrap();
        for index in 0..45 {
            assert_eq!(
                loaded.get(&id(index)),
                map.get(&id(index)),
                "loaded name {index}"
            );
        }
        assert_eq!(
            loaded.values().copied().collect::<Vec<_>>(),
            map.values().copied().collect::<Vec<_>>()
        );
    }

    /// A save naming a definition by an id past any match's names fails to
    /// load, instead of taking memory for a place for every id up to it.
    #[test]
    fn a_save_naming_an_id_past_any_names_fails_to_load() {
        for index in [u32::MAX, MOST_PLACES as u32] {
            let saved = format!("{{\"{index}\":1}}");
            assert!(
                serde_json::from_str::<Definitions<i32>>(&saved).is_err(),
                "name id {index}"
            );
        }
        let loaded: Definitions<i32> = serde_json::from_str("{\"9\":1}").unwrap();
        assert_eq!(loaded.get(&id(9)), Some(&1));
    }
}
