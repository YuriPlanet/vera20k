//! Which object a recorded order means. A recording names objects by the
//! original game's IDs, which VERA's objects carry as their native IDs;
//! VERA's own orders use stable IDs.

use std::collections::HashMap;

use crate::sim::command::{CommandRecord, EXTENDED_CELL_TARGET_KIND_V1};
use crate::sim::world::Simulation;

/// `RTTI_NONE` and `CellClass`: a target with no object in it.
const KIND_NONE: u8 = 0;
const KIND_CELL: u8 = 0x0b;

/// What an order's objects are in this match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Named {
    /// It names none.
    Nothing,
    /// The object ordered is the player's own.
    Own,
    /// It belongs to someone else.
    Foreign,
    /// One of them does not exist.
    Unknown,
}

#[derive(Clone)]
struct Known {
    stable: u64,
    /// The house it belongs to, by position, or did when it was last there.
    house: Option<usize>,
}

/// Every object seen so far, by its native ID. An object stays listed once it
/// is gone: the order's own checks decide what a dead target means.
#[derive(Default, Clone)]
pub(super) struct RecordedObjects {
    /// `None` once two objects had the same ID, which then names neither.
    known: HashMap<i32, Option<Known>>,
}

impl RecordedObjects {
    pub(super) fn storage(&self) -> usize {
        self.known.capacity() * size_of::<(i32, Option<Known>)>()
    }

    /// Lists the objects on the map before a frame's orders. An order can only
    /// name an object its player already saw.
    pub(super) fn observe(&mut self, sim: &Simulation) {
        let houses = sim.houses().order();
        for (id, entity, _) in sim.entities().iter_with_hot() {
            let house = houses.iter().position(|&house| house == entity.owner());
            self.add(entity.native_unique_id(), id, house);
        }
        for (&id, object) in sim.terrain_objects().objects() {
            if let Some(native) = object.native_unique_id() {
                self.add(native, id, None);
            }
        }
    }

    pub(super) fn add(&mut self, native: i32, stable: u64, house: Option<usize>) {
        if native > 0 {
            let new = Known { stable, house };
            self.known
                .entry(native)
                .and_modify(|known| {
                    if let Some(old) = known {
                        if old.stable == stable {
                            old.house = house;
                        } else {
                            *known = None;
                        }
                    }
                })
                .or_insert(Some(new));
        }
    }

    /// Rewrites the object IDs in `record` to stable ones. When one names no
    /// known object the whole order is to be left out, because an order
    /// without its target could be a different one.
    pub(super) fn resolve(&self, record: &mut CommandRecord) -> Named {
        let house = usize::try_from(record.house_id()).ok();
        let mut named = Named::Nothing;
        let tokens = object_tokens(record.opcode());
        let payload = record.payload_mut();
        for &at in tokens {
            let Some(&[a, b, c, d, kind]) = payload.get(at..).and_then(<[u8]>::first_chunk) else {
                return Named::Unknown;
            };
            let native = i32::from_le_bytes([a, b, c, d]);
            if matches!(kind, KIND_NONE | KIND_CELL | EXTENDED_CELL_TARGET_KIND_V1)
                || matches!(native, 0 | -1)
            {
                continue;
            }
            let Some(known) = self.known.get(&native).and_then(Option::as_ref) else {
                return Named::Unknown;
            };
            let Ok(id) = i32::try_from(known.stable) else {
                return Named::Unknown;
            };
            for (byte, new) in payload.iter_mut().skip(at).zip(id.to_le_bytes()) {
                *byte = new;
            }
            // The first one is the object ordered; the others are its targets.
            if at == 0 {
                named = if house.is_some() && known.house == house {
                    Named::Own
                } else {
                    Named::Foreign
                };
            } else if named == Named::Nothing {
                named = Named::Own;
            }
        }
        named
    }
}

/// Where each original event holds a `TargetClass` (an ID and a kind byte).
fn object_tokens(opcode: u8) -> &'static [usize] {
    match opcode {
        // MEGAMISSION: the actor, its target, destination and follow.
        0x04 => &[0, 7, 12, 17],
        // MEGAMISSION_F.
        0x05 => &[0, 6, 11],
        // ARCHIVE and 0x2A: the object, then where it points.
        0x1e | 0x2a => &[0, 5],
        0x01 | 0x02 | 0x06 | 0x07 | 0x09 | 0x0a | 0x11 | 0x15 | 0x16 | 0x2c => &[0],
        _ => &[],
    }
}

#[cfg(all(test, tests_scenario))]
mod tests {
    use super::*;

    fn token(id: i32, kind: u8) -> [u8; 5] {
        let [a, b, c, d] = id.to_le_bytes();
        [a, b, c, d, kind]
    }

    fn mission(tokens: [[u8; 5]; 4]) -> CommandRecord {
        let mut body = vec![0; 22];
        for (at, token) in [0, 7, 12, 17].into_iter().zip(tokens) {
            body[at..at + 5].copy_from_slice(&token);
        }
        CommandRecord::encode(0x04, 1, 30, &body).unwrap()
    }

    #[test]
    fn an_order_names_the_same_objects_by_their_stable_ids() {
        let mut objects = RecordedObjects::default();
        objects.add(1_020_000, 7, Some(1));
        objects.add(1_020_009, 8, Some(0));
        let mut order = mission([
            token(1_020_000, 0x34),
            token(1_020_009, 0x34),
            // A cell and an empty slot are no object IDs.
            token(1_020_000, KIND_CELL),
            token(1_020_000, KIND_NONE),
        ]);
        // Only the object ordered has to be the player's.
        assert_eq!(objects.resolve(&mut order), Named::Own);
        let expected = mission([
            token(7, 0x34),
            token(8, 0x34),
            token(1_020_000, KIND_CELL),
            token(1_020_000, KIND_NONE),
        ]);
        assert_eq!(order, expected);
    }

    #[test]
    fn an_order_to_another_players_object_is_told_apart() {
        let none = token(0, KIND_NONE);
        let mut objects = RecordedObjects::default();
        let resolve = |objects: &RecordedObjects| {
            objects.resolve(&mut mission([token(1_020_000, 0x34), none, none, none]))
        };
        for (house, named) in [
            (Some(0), Named::Foreign),
            (None, Named::Foreign),
            // Its owner is the one of the last frame it was there.
            (Some(1), Named::Own),
        ] {
            objects.add(1_020_000, 7, house);
            assert_eq!(resolve(&objects), named);
        }
    }

    #[test]
    fn an_unknown_or_reused_id_leaves_the_order_out() {
        let mut objects = RecordedObjects::default();
        objects.add(1_020_000, 7, Some(1));
        objects.add(1_020_000, 7, Some(1));
        objects.add(0, 9, Some(1));
        let none = token(0, KIND_NONE);
        let known = token(1_020_000, 0x34);
        let resolve = |objects: &RecordedObjects, tokens| objects.resolve(&mut mission(tokens));
        assert_eq!(resolve(&objects, [known, none, none, none]), Named::Own);
        let unknown = token(1_020_001, 0x34);
        assert_eq!(
            resolve(&objects, [known, unknown, none, none]),
            Named::Unknown
        );
        objects.add(1_020_000, 12, Some(1));
        objects.add(1_020_000, 12, Some(1));
        assert_eq!(resolve(&objects, [known, none, none, none]), Named::Unknown);
    }

    #[test]
    fn an_order_without_objects_is_unchanged() {
        let produce = CommandRecord::encode(0x0e, 0, 5, &[1; 12]).unwrap();
        let mut order = produce.clone();
        assert_eq!(
            RecordedObjects::default().resolve(&mut order),
            Named::Nothing
        );
        assert_eq!(order, produce);
    }
}
