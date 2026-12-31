// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Bridge the released save order and the early column-store layouts.
//! Released files place selection and the rearm timer in the cold
//! fields. The development writer put the timer next to the last shot.
//! Each synchronous serde call owns its temporary column values.
//! Restore the enclosing scope on error, nesting, and unwinding.

use super::Seldom;
use crate::sim::combat::{rof::RearmTimer, state::LastFireFrame};
use crate::sim::shield_state::ShieldState;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::{Cell, RefCell};

thread_local! {
    static COLUMNS: RefCell<Option<Columns>> = const { RefCell::new(None) };
    static EARLY: Cell<bool> = const { Cell::new(false) };
}

/// Set a `RefCell<Option<T>>` for one call, restoring the previous value
/// on return and on unwind, like [`scoped`] for a `Copy` cell.
fn scoped_refcell<T, R>(cell: &RefCell<Option<T>>, value: Option<T>, f: impl FnOnce() -> R) -> R {
    struct Restore<'a, T>(&'a RefCell<Option<T>>, Option<T>);
    impl<T> Drop for Restore<'_, T> {
        fn drop(&mut self) {
            *self.0.borrow_mut() = self.1.take();
        }
    }
    let previous = std::mem::replace(&mut *cell.borrow_mut(), value);
    let _reset = Restore(cell, previous);
    f()
}

fn scoped<T: Copy, R>(cell: &Cell<T>, value: T, f: impl FnOnce() -> R) -> R {
    struct Restore<'a, T: Copy>(&'a Cell<T>, T);
    impl<T: Copy> Drop for Restore<'_, T> {
        fn drop(&mut self) {
            self.0.set(self.1);
        }
    }
    let _reset = Restore(cell, cell.replace(value));
    f()
}

/// Only the snapshot reader calls this, after verifying the header.
pub fn read_early_columns<T>(read: impl FnOnce() -> T) -> T {
    EARLY.with(|cell| scoped(cell, true, read))
}

#[derive(Clone, Default)]
struct Columns {
    rearm: RearmTimer,
    selected: bool,
    shield: Option<Box<ShieldState>>,
    saved_shield: Option<Box<ShieldState>>,
}

// A standalone cold record has no enclosing row to update.
fn read_column(cell: &RefCell<Option<Columns>>, write: impl FnOnce(&mut Columns)) {
    let row = cell.borrow_mut().take();
    if let Some(mut row) = row {
        write(&mut row);
        *cell.borrow_mut() = Some(row);
    }
}

/// Both markers occupy zero bytes on live units.
#[derive(Clone, Debug, Default)]
pub(super) struct SelectionSlot;

impl Serialize for SelectionSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let selected = COLUMNS
            .with(|cell| cell.borrow().as_ref().map_or(false, |row| row.selected));
        selected.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SelectionSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let selected = bool::deserialize(deserializer)?;
        COLUMNS.with(|cell| read_column(cell, |row| row.selected = selected));
        Ok(Self)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct RearmSlot;

impl Serialize for RearmSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let timer = COLUMNS.with(|cell| {
            cell.borrow()
                .as_ref()
                .map_or_else(RearmTimer::default, |row| row.rearm)
        });
        timer.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RearmSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let timer = RearmTimer::deserialize(deserializer)?;
        COLUMNS.with(|cell| read_column(cell, |row| row.rearm = timer));
        Ok(Self)
    }
}

/// The serialized position of the shield column. Serializing reads the
/// enclosing `SavedCold` row; deserializing writes the decoded value
/// into the enclosing `LoadedCold` row.
#[derive(Clone, Debug, Default)]
pub(super) struct ShieldSlot;

impl Serialize for ShieldSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Clone the row value so the borrow ends before the serializer
        // runs; `ShieldState` is `Clone`.
        let shield: Option<ShieldState> = COLUMNS.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|row| row.shield.as_deref())
                .cloned()
        });
        shield.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ShieldSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let shield = Option::<Box<ShieldState>>::deserialize(deserializer)?;
        COLUMNS.with(|cell| read_column(cell, |row| row.shield = shield));
        Ok(Self)
    }
}

/// The serialized position of the parked shield column.
#[derive(Clone, Debug, Default)]
pub(super) struct SavedShieldSlot;

impl Serialize for SavedShieldSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let saved_shield: Option<ShieldState> = COLUMNS.with(|cell| {
            cell.borrow()
                .as_ref()
                .and_then(|row| row.saved_shield.as_deref())
                .cloned()
        });
        saved_shield.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SavedShieldSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let saved_shield = Option::<Box<ShieldState>>::deserialize(deserializer)?;
        COLUMNS.with(|cell| read_column(cell, |row| row.saved_shield = saved_shield));
        Ok(Self)
    }
}

pub(super) struct SavedCold<'a>(
    pub &'a Seldom,
    pub RearmTimer,
    pub bool,
    pub Option<&'a ShieldState>,
    pub Option<&'a ShieldState>,
);

impl Serialize for SavedCold<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let columns = Columns {
            rearm: self.1,
            selected: self.2,
            shield: self.3.map(|shield| Box::new(shield.clone())),
            saved_shield: self.4.map(|shield| Box::new(shield.clone())),
        };
        COLUMNS.with(|cell| scoped_refcell(cell, Some(columns), || self.0.serialize(serializer)))
    }
}

pub(super) struct LoadedCold(
    pub Box<Seldom>,
    pub RearmTimer,
    pub bool,
    pub Option<Box<ShieldState>>,
    pub Option<Box<ShieldState>>,
);

impl<'de> Deserialize<'de> for LoadedCold {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        COLUMNS.with(|cell| {
            scoped_refcell(cell, Some(Columns::default()), || {
                let cold = Box::<Seldom>::deserialize(deserializer)?;
                let mut row = cell.borrow_mut().take().expect("active entity row");
                Ok(Self(
                    cold,
                    row.rearm,
                    row.selected,
                    row.shield.take(),
                    row.saved_shield.take(),
                ))
            })
        })
    }
}

#[derive(Default)]
pub(super) struct Firing(pub LastFireFrame, pub Option<RearmTimer>);

impl<'de> Deserialize<'de> for Firing {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if EARLY.get() {
            let (last, rearm) = <(LastFireFrame, RearmTimer)>::deserialize(deserializer)?;
            Ok(Self(last, Some(rearm)))
        } else {
            Ok(Self(LastFireFrame::deserialize(deserializer)?, None))
        }
    }
}

pub(super) fn read_warp<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    if EARLY.get() {
        bool::deserialize(deserializer).map(Some)
    } else {
        Option::<bool>::deserialize(deserializer)
    }
}
