use std::cell::RefCell;
use std::collections::BTreeMap;

use serde::de::Deserializer;
use serde::de::{self, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::sim::slave_manager::SlaveManager;
use crate::util::save_codec;

/// Zero-sized old-layout field; it stores nothing on the entity.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Slot;

/// Reads no bytes in a current save, matching the skipped writer.
struct AbsentSlot;

impl<'de> Visitor<'de> for AbsentSlot {
    type Value = Slot;

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("no slave manager cache in this layout")
    }

    fn visit_unit<E: de::Error>(self) -> Result<Slot, E> {
        Ok(Slot)
    }
}

thread_local! {
    /// Records a fixture seeds before [`save_codec::serialize_previous`].
    static WRITE: RefCell<BTreeMap<u64, SlaveManager>> = const { RefCell::new(BTreeMap::new()) };
    /// Records an old layout decoded, keyed by the master that carried them.
    static DECODED: RefCell<BTreeMap<u64, SlaveManager>> = const { RefCell::new(BTreeMap::new()) };
}

pub(super) fn absent(_slot: &Slot) -> bool {
    !save_codec::historical_layout()
}

pub(super) fn serialize<S: Serializer>(_slot: &Slot, serializer: S) -> Result<S::Ok, S::Error> {
    let carrier = super::legacy_bomb_wire::carrier();
    let manager = WRITE.with(|write| write.borrow().get(&carrier).cloned());
    Option::<Box<SlaveManager>>::serialize(&manager.map(Box::new), serializer)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Slot, D::Error> {
    if !save_codec::historical_layout() {
        return deserializer.deserialize_unit_struct("ManagerCache", AbsentSlot);
    }
    let manager = Option::<Box<SlaveManager>>::deserialize(deserializer)?;
    if let Some(manager) = manager {
        let carrier = super::legacy_bomb_wire::carrier();
        if carrier != u64::MAX {
            DECODED.with(|decoded| decoded.borrow_mut().insert(carrier, *manager));
        }
    }
    Ok(Slot)
}

/// Fixtures install the record an old writer emits for `carrier`.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn seed(carrier: u64, manager: SlaveManager) {
    WRITE.with(|write| write.borrow_mut().insert(carrier, manager));
}

/// Take the old layout's decoded records, clearing them for the next load.
pub(super) fn take_decoded() -> BTreeMap<u64, SlaveManager> {
    DECODED.with(|decoded| std::mem::take(&mut *decoded.borrow_mut()))
}

/// Drop records a failed or partial old-layout decode left behind.
pub(super) fn clear_decoded() {
    DECODED.with(|decoded| decoded.borrow_mut().clear());
}
