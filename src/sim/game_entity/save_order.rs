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
    ares_wave_weapon_slot: u8,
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

/// The Ares wave weapon slot (`ares_wave_weapon_slot`) at its released
/// position inside `AresPart`. The `EntityStore` column owns the value;
/// this placeholder serializes the enclosing row's slot and captures
/// the loaded `u8` into the enclosing `Columns` scope, leaving the
/// placeholder at its default so a wave-slot-only save materializes no
/// `AresPart`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct AresWaveWeaponSlot;

impl Serialize for AresWaveWeaponSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        COLUMNS
            .get()
            .unwrap_or_default()
            .ares_wave_weapon_slot
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AresWaveWeaponSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let slot = u8::deserialize(deserializer)?;
        read_column(|row| row.ares_wave_weapon_slot = slot);
        Ok(Self)
    }
}

pub(super) struct SavedCold<'a>(pub &'a Seldom, pub RearmTimer, pub bool, pub u8);

impl Serialize for SavedCold<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let columns = Columns {
            rearm: self.1,
            selected: self.2,
            ares_wave_weapon_slot: self.3,
        };
        COLUMNS.with(|cell| scoped(cell, Some(columns), || self.0.serialize(serializer)))
    }
}

pub(super) struct LoadedCold(pub Box<Seldom>, pub RearmTimer, pub bool, pub u8);

impl<'de> Deserialize<'de> for LoadedCold {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        COLUMNS.with(|cell| {
            scoped(cell, Some(Columns::default()), || {
                let cold = Box::<Seldom>::deserialize(deserializer)?;
                let row = cell.get().expect("active entity row");
                Ok(Self(
                    cold,
                    row.rearm,
                    row.selected,
                    row.ares_wave_weapon_slot,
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
