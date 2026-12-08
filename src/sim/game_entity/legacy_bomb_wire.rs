use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use serde::de::Deserializer;
use serde::de::{self, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::sim::bomb::Bomb;
use crate::util::save_codec;

const NO_ENTITY: u64 = u64::MAX;

/// Zero-sized old-layout field; it stores nothing on the entity.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Slot;

/// Reads no bytes in a current save, matching the skipped writer.
struct AbsentSlot;

impl<'de> Visitor<'de> for AbsentSlot {
    type Value = Slot;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("no bomb cache in this layout")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Slot, E> {
        Ok(Slot)
    }
}

thread_local! {
    static CURRENT: Cell<u64> = const { Cell::new(NO_ENTITY) };
    /// Bombs a fixture seeds before [`save_codec::serialize_previous`].
    static WRITE: RefCell<BTreeMap<u64, Bomb>> = const { RefCell::new(BTreeMap::new()) };
    /// Bombs an old layout decoded, keyed by the entity that carried them.
    static DECODED: RefCell<BTreeMap<u64, Bomb>> = const { RefCell::new(BTreeMap::new()) };
}

pub(super) fn absent(_slot: &Slot) -> bool {
    !save_codec::historical_layout()
}

/// The entity the historical codec is reading or writing right now.
pub(super) fn carrier() -> u64 {
    CURRENT.with(|current| current.get())
}

pub(super) fn serialize_stable_id<S: Serializer>(
    id: &u64,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    CURRENT.with(|current| current.set(*id));
    serializer.serialize_u64(*id)
}

pub(super) fn deserialize_stable_id<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<u64, D::Error> {
    let id = u64::deserialize(deserializer)?;
    CURRENT.with(|current| current.set(id));
    Ok(id)
}

pub(super) fn serialize<S: Serializer>(_slot: &Slot, serializer: S) -> Result<S::Ok, S::Error> {
    let carrier = CURRENT.with(Cell::get);
    let bomb = WRITE.with(|write| write.borrow().get(&carrier).cloned());
    Option::<Box<Bomb>>::serialize(&bomb.map(Box::new), serializer)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Slot, D::Error> {
    if !save_codec::historical_layout() {
        return deserializer.deserialize_unit_struct("ManagerCache", AbsentSlot);
    }
    let bomb = Option::<Box<Bomb>>::deserialize(deserializer)?;
    if let Some(bomb) = bomb {
        let carrier = CURRENT.with(Cell::get);
        if carrier != NO_ENTITY {
            DECODED.with(|decoded| decoded.borrow_mut().insert(carrier, *bomb));
        }
    }
    Ok(Slot)
}

/// Fixtures install the record an old writer emits for `carrier`.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn seed(carrier: u64, bomb: Bomb) {
    WRITE.with(|write| write.borrow_mut().insert(carrier, bomb));
}

/// Take the old layout's decoded records, clearing them for the next load.
pub(super) fn take_decoded() -> BTreeMap<u64, Bomb> {
    DECODED.with(|decoded| std::mem::take(&mut *decoded.borrow_mut()))
}

/// Drop records a failed or partial old-layout decode left behind.
pub(super) fn clear_decoded() {
    DECODED.with(|decoded| decoded.borrow_mut().clear());
}
