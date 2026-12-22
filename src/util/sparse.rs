//! Out-of-line storage for state most objects never write.
//!
//! [`Sparse<T>`] stands for a `T` that most of its holders leave at its
//! default. It keeps nothing until the value is first written, and then
//! keeps it in its own allocation. A record with 20,000 instances carries a
//! pointer in each instead of the whole value, and a copy of a record that
//! never wrote it copies none of it.
//!
//! Reads go through `Deref`, where an unwritten value reads as
//! [`SparseDefault::sparse_default`], and writes through `DerefMut`, so
//! owners keep their code. It never changes a value: `Debug`, serialization
//! and the saved layout are those of the content, an unwritten value saves
//! as the default, and a loaded default takes no storage again.

use std::ops::{Deref, DerefMut};

/// A type a [`Sparse`] can hold: its `Default` is what an unwritten value
/// reads as.
pub trait SparseDefault: Default + PartialEq + 'static {
    /// `Self::default()`, built once.
    fn sparse_default() -> &'static Self;
}

/// A `T` kept out of line, and not kept at all until it is first written.
pub struct Sparse<T>(Option<Box<T>>);

impl<T> Sparse<T> {
    /// An unwritten slot, usable in a shared default record.
    pub const EMPTY: Self = Self(None);

    /// Lend only an existing value. Clearing a missing link or advancing
    /// an inactive timer must not allocate its default state.
    #[inline]
    pub fn stored_mut(&mut self) -> Option<&mut T> {
        self.0.as_deref_mut()
    }

    /// Whether the value has storage of its own. In-place edits retain
    /// the allocation even at the default. Loading or explicitly storing
    /// the default releases it.
    #[inline]
    pub fn is_stored(&self) -> bool {
        self.0.is_some()
    }
}

impl<T: SparseDefault> Sparse<T> {
    /// Store `value` out of line only when it differs from the sparse default.
    #[inline]
    pub fn from_value(value: T) -> Self {
        let mut slot = Self::EMPTY;
        slot.set_value(value);
        slot
    }

    /// Retain the allocation across replacements and release it on reset.
    #[inline]
    pub fn set_value(&mut self, value: T) {
        if value == *T::sparse_default() {
            self.0 = None;
        } else if let Some(slot) = self.stored_mut() {
            *slot = value;
        } else {
            self.0 = Some(Box::new(value));
        }
    }
}

impl<T> Default for Sparse<T> {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl<T: Clone> Clone for Sparse<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }

    fn clone_from(&mut self, source: &Self) {
        self.0.clone_from(&source.0);
    }
}

impl<T: SparseDefault> Deref for Sparse<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        match &self.0 {
            Some(value) => value,
            None => T::sparse_default(),
        }
    }
}

impl<T: SparseDefault> DerefMut for Sparse<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        self.0.get_or_insert_with(Box::default)
    }
}

impl<T: SparseDefault + PartialEq> PartialEq for Sparse<T> {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl<T: SparseDefault + Eq> Eq for Sparse<T> {}

impl<T: SparseDefault + std::hash::Hash> std::hash::Hash for Sparse<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

impl<T: SparseDefault + std::fmt::Debug> std::fmt::Debug for Sparse<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl<T: SparseDefault + serde::Serialize> serde::Serialize for Sparse<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

impl<'de, T: SparseDefault + serde::Deserialize<'de>> serde::Deserialize<'de> for Sparse<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        T::deserialize(deserializer).map(Self::from_value)
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use crate::util::save_codec;

    #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
    struct Slots {
        variant: i32,
        ids: [Option<u64>; 3],
    }

    const UNWRITTEN: Slots = Slots {
        variant: -1,
        ids: [None; 3],
    };

    impl Default for Slots {
        fn default() -> Self {
            UNWRITTEN
        }
    }

    impl SparseDefault for Slots {
        fn sparse_default() -> &'static Self {
            &UNWRITTEN
        }
    }

    #[test]
    fn stored_mut_never_allocates_and_replacing_reuses_a_live_slot() {
        let mut slot = Sparse::<Slots>::EMPTY;
        assert!(slot.stored_mut().is_none());
        assert!(!slot.is_stored());
        slot.set_value(Slots {
            variant: 2,
            ..UNWRITTEN
        });
        let ptr = std::ptr::from_ref(&*slot);
        slot.set_value(Slots {
            variant: 3,
            ..UNWRITTEN
        });
        assert_eq!(std::ptr::from_ref(&*slot), ptr);
        assert_eq!(slot.variant, 3);
        let source = Sparse::from_value(Slots {
            variant: 4,
            ..UNWRITTEN
        });
        slot.clone_from(&source);
        assert_eq!(std::ptr::from_ref(&*slot), ptr);
        slot.stored_mut().unwrap().variant = 5;
        assert_eq!(source.variant, 4);
        slot.set_value(UNWRITTEN);
        assert!(!slot.is_stored());
        assert_eq!(*slot, UNWRITTEN);
    }

    #[test]
    fn an_unwritten_value_reads_as_the_default_and_stores_nothing_until_written() {
        let mut value = Sparse::<Slots>::default();
        assert_eq!(*value, UNWRITTEN);
        assert!(!value.is_stored());
        let copy = value.clone();
        value.ids[1] = Some(7);
        assert!(value.is_stored());
        assert_eq!(value.ids, [None, Some(7), None]);
        assert_eq!(value.clone().ids, value.ids);
        assert_eq!(*copy, UNWRITTEN);
        assert!(!copy.is_stored());
    }

    #[test]
    fn it_saves_as_its_content_and_a_loaded_default_stores_nothing() {
        let mut value = Sparse::<Slots>::default();
        assert_eq!(
            save_codec::serialize(&value).unwrap(),
            save_codec::serialize(&UNWRITTEN).unwrap()
        );
        value.variant = 4;
        let written = Slots {
            variant: 4,
            ..UNWRITTEN
        };
        let bytes = save_codec::serialize(&value).unwrap();
        assert_eq!(bytes, save_codec::serialize(&written).unwrap());
        let loaded: Sparse<Slots> = save_codec::deserialize(&bytes).unwrap();
        assert!(loaded.is_stored());
        assert_eq!(*loaded, written);
        // Written back to the default it still saves as the default, which
        // loads without storage.
        value.variant = -1;
        let bytes = save_codec::serialize(&value).unwrap();
        let loaded: Sparse<Slots> = save_codec::deserialize(&bytes).unwrap();
        assert!(!loaded.is_stored());
        assert_eq!(
            save_codec::layout::describe::<Sparse<Slots>>().unwrap(),
            save_codec::layout::describe::<Slots>().unwrap()
        );
    }

    #[test]
    fn unwritten_and_reset_to_default_compare_and_hash_equal() {
        use std::hash::{Hash, Hasher};

        #[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
        struct Counter {
            value: i32,
        }

        impl SparseDefault for Counter {
            fn sparse_default() -> &'static Self {
                static DEFAULT: Counter = Counter { value: 0 };
                &DEFAULT
            }
        }

        let hash_of = |value: &Sparse<Counter>| {
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            value.hash(&mut hasher);
            hasher.finish()
        };

        let unwritten = Sparse::<Counter>::default();
        let mut reset = Sparse::<Counter>::default();
        reset.value = 5;
        reset.value = 0;
        assert!(reset.is_stored());
        assert_eq!(unwritten, reset);
        assert_eq!(hash_of(&unwritten), hash_of(&reset));
    }
}
