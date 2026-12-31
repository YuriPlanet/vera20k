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
use crate::sim::spawn_manager_state::SpawnOwner;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::Cell;

thread_local! {
    static COLUMNS: Cell<Option<Columns>> = const { Cell::new(None) };
    static EARLY: Cell<bool> = const { Cell::new(false) };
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

#[derive(Clone, Copy, Default)]
struct Columns {
    rearm: RearmTimer,
    selected: bool,
    spawn_owner: SpawnOwner,
}

// A standalone cold record has no enclosing row to update.
fn read_column(write: impl FnOnce(&mut Columns)) {
    if let Some(mut row) = COLUMNS.get() {
        write(&mut row);
        COLUMNS.set(Some(row));
    }
}

/// Both markers occupy zero bytes on live units.
#[derive(Clone, Debug, Default)]
pub(super) struct SelectionSlot;

impl Serialize for SelectionSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        COLUMNS
            .get()
            .unwrap_or_default()
            .selected
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SelectionSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let selected = bool::deserialize(deserializer)?;
        read_column(|row| row.selected = selected);
        Ok(Self)
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct RearmSlot;

impl Serialize for RearmSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        COLUMNS
            .get()
            .unwrap_or_default()
            .rearm
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RearmSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let timer = RearmTimer::deserialize(deserializer)?;
        read_column(|row| row.rearm = timer);
        Ok(Self)
    }
}

/// The serialized position of the spawn-owner column. Serializes the
/// enclosing row's `SpawnOwner` directly and, on decode, deserializes a
/// `SpawnOwner` directly into the row — never through `deserialize_struct`
/// under this slot's name — so the traced layout still shows
/// `spawn_owner_id` of type `Option<u64>` at its released position.
#[derive(Clone, Debug, Default)]
pub(super) struct SpawnOwnerSlot;

impl Serialize for SpawnOwnerSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        COLUMNS
            .get()
            .unwrap_or_default()
            .spawn_owner
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SpawnOwnerSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let spawn_owner = SpawnOwner::deserialize(deserializer)?;
        read_column(|row| row.spawn_owner = spawn_owner);
        Ok(Self)
    }
}

pub(super) struct SavedCold<'a>(pub &'a Seldom, pub RearmTimer, pub bool, pub SpawnOwner);

impl Serialize for SavedCold<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let columns = Columns {
            rearm: self.1,
            selected: self.2,
            spawn_owner: self.3,
        };
        COLUMNS.with(|cell| scoped(cell, Some(columns), || self.0.serialize(serializer)))
    }
}

pub(super) struct LoadedCold(pub Box<Seldom>, pub RearmTimer, pub bool, pub SpawnOwner);

impl<'de> Deserialize<'de> for LoadedCold {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        COLUMNS.with(|cell| {
            scoped(cell, Some(Columns::default()), || {
                let cold = Box::<Seldom>::deserialize(deserializer)?;
                let row = cell.get().expect("active entity row");
                Ok(Self(cold, row.rearm, row.selected, row.spawn_owner))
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
