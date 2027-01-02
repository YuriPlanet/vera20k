use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use serde::de::Deserializer;
use serde::de::{self, Visitor};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::sim::bomb_state::Bomb;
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
    // One old writer emits the fixture's bomb; the seed must not outlive that
    // write and reach a later entity with the same stable id.
    let bomb = WRITE.with(|write| write.borrow_mut().remove(&carrier));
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

/// Drop seeds a fixture never wrote, so they cannot reach another fixture.
pub(super) fn clear_seeded() {
    WRITE.with(|write| write.borrow_mut().clear());
}

#[cfg(all(test, tests_sim_world))]
mod tests {
    use serde::{Deserialize, Serialize};

    use super::*;
    use crate::util::save_codec;

    #[derive(Serialize)]
    struct Wire {
        #[serde(serialize_with = "super::serialize_stable_id")]
        stable_id: u64,
        #[serde(
            rename = "bomb",
            skip_serializing_if = "super::absent",
            serialize_with = "super::serialize"
        )]
        slot: Slot,
    }

    #[derive(Deserialize)]
    struct Decoded {
        #[serde(deserialize_with = "super::deserialize_stable_id")]
        stable_id: u64,
        #[expect(
            dead_code,
            reason = "serde deserialize_with hook captures legacy save layout"
        )]
        #[serde(rename = "bomb", default, deserialize_with = "super::deserialize")]
        slot: Slot,
    }

    /// A fixture seed belongs to one old-layout write; a second entity with
    /// the same stable id must not inherit it.
    #[test]
    fn an_old_writer_emits_a_seeded_bomb_once() {
        let previous = save_codec::PreviousLayout {
            absent_fields: &[],
            common_absent_fields: &[],
            always_absent_fields: &[],
            absent_fills: &[],
            removed_fields: &[("GameEntity", &["bomb", "miner", "slave_manager"])],
            widened_fields: &[],
            absent_variants: &[],
            shifted_variants: &[],
        };
        let house = crate::sim::intern::test_intern("Americans");
        seed(7, Bomb::for_test(Some(7), house, 5, 50));

        let first = save_codec::serialize_previous(
            &Wire {
                stable_id: 7,
                slot: Slot,
            },
            &previous,
        )
        .unwrap();
        let (decoded, _) =
            save_codec::deserialize_previous::<Decoded>(&first, previous, &mut Vec::new()).unwrap();
        assert_eq!(decoded.stable_id, 7);
        assert!(take_decoded().contains_key(&7));

        let second = save_codec::serialize_previous(
            &Wire {
                stable_id: 7,
                slot: Slot,
            },
            &previous,
        )
        .unwrap();
        let _: (Decoded, &[u8]) =
            save_codec::deserialize_previous(&second, previous, &mut Vec::new()).unwrap();
        assert!(
            take_decoded().is_empty(),
            "the seed is consumed by the write that named its carrier"
        );
    }
}
