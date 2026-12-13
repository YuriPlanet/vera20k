// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Bridge the released save order and the early column-store layouts.
//! The live timer belongs only to the hot row. Released files put it
//! inside the cold fields, while the development writer put it next to
//! the last shot. Each synchronous serde call owns its temporary value.
//! Restore the enclosing scope on error, nesting, and unwinding.

use super::Seldom;
use crate::sim::combat::{rof::RearmTimer, world_fire::LastFireFrame};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::cell::Cell;

thread_local! {
    static REARM: Cell<Option<RearmTimer>> = const { Cell::new(None) };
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

/// A position in the file. This occupies no bytes in a live unit.
#[derive(Clone, Debug, Default)]
pub(super) struct RearmSlot;

impl Serialize for RearmSlot {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        REARM.get().unwrap_or_default().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RearmSlot {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let timer = RearmTimer::deserialize(deserializer)?;
        REARM.set(Some(timer));
        Ok(Self)
    }
}

pub(super) struct SavedCold<'a>(pub &'a Seldom, pub RearmTimer);

impl Serialize for SavedCold<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        REARM.with(|cell| scoped(cell, Some(self.1), || self.0.serialize(serializer)))
    }
}

pub(super) struct LoadedCold(pub Box<Seldom>, pub RearmTimer);

impl<'de> Deserialize<'de> for LoadedCold {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        REARM.with(|cell| {
            scoped(cell, None, || {
                let cold = Box::<Seldom>::deserialize(deserializer)?;
                Ok(Self(cold, cell.get().unwrap_or_default()))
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
