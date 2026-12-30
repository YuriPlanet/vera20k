// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Persistent drawing layers. Only shared members are saved and hashed.
//! Shared and local effects can be drawn together without either changing
//! the other's removal order. Ground uses a separate draw-time sort key.

use super::is_local_anim_id;
use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

use crate::util::lookup_hash::LookupMap;

/// Native layer index; -1 (no display) is represented by `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DisplayLayer(u8);

/// A picture orders each layer by ground key, optional depth tiebreak and
/// Tank Bunker order, submission and stable ID. Only draws with a Display
/// registration participate in picking. `ground_tiebreak` and
/// `ground_internal` are zero in stock games. With FixOriginalBugs,
/// `ground_tiebreak` holds the ground object's Y coordinate, so objects with
/// equal GetYSort values draw right to left instead of by submission; an
/// occupied Tank Bunker's slot animations and vehicle sort at the bunker's key
/// and tiebreak, and `ground_internal` keeps their own GetYSort order there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DrawSlot {
    pub layer: DisplayLayer,
    pub ground_key: i32,
    pub ground_tiebreak: i32,
    pub ground_internal: i32,
    pub submission: u64,
    pub id: u64,
    pub registered: bool,
}

impl DrawSlot {
    pub fn member(&self) -> Option<(DisplayLayer, u64)> {
        self.registered.then_some((self.layer, self.id))
    }
}

impl DisplayLayer {
    /// Below ground, including a tunnelling vehicle.
    pub const UNDERGROUND: Self = Self(0);
    pub const SURFACE: Self = Self(1);
    pub const GROUND: Self = Self(2);
    pub const AIR: Self = Self(3);
    pub const TOP: Self = Self(4);

    /// Class-specific height and locomotor overrides stay with the caller.
    pub fn for_object(in_air: bool, height: impl FnOnce() -> i32, cruise_height: i32) -> Self {
        if !in_air {
            return Self::GROUND;
        }
        let height = height();
        if height == 0 {
            Self::GROUND
        } else if height < cruise_height {
            Self::AIR
        } else {
            Self::TOP
        }
    }

    pub fn from_index(index: u8) -> Option<Self> {
        (index < 5).then_some(Self(index))
    }

    /// Number used in layer order.
    pub fn index(self) -> u8 {
        self.0
    }
}

/// The reverse index is just a location. The layer owns both columns
/// needed for the draw walk and moves them together on removal.
#[derive(Debug, Clone, Copy)]
struct Registration {
    layer: DisplayLayer,
    index: u32,
}

#[derive(Debug, Default, Clone)]
struct Members {
    ids: Vec<u64>,
    order: Vec<u64>,
}

#[derive(Debug, Default, Clone)]
pub struct DisplayLayers {
    /// Shared members per layer, each an unordered set kept by `swap_remove`.
    layers: [Members; 5],
    /// Rebuilt from the vectors on deserialize; updated only by submit/remove.
    registered: LookupMap<u64, Registration>,
    /// Shared submissions so far: the next shared member's place in
    /// submission order ([`Self::submission_order`]). Derived like
    /// `registered`, never saved or hashed.
    submissions: u64,
    /// Local anims per layer (`is_local_anim_id`).
    /// Kept apart from `layers` so that a swap on their removal never moves a
    /// shared member: every game holds each shared vector in the same order.
    /// Never saved or hashed.
    local_layers: [Members; 5],
}

impl DisplayLayers {
    /// `layer`'s shared members, as a set in no particular order (see
    /// [`Self::submit`]) and leaving out local anims ([`Self::local_members`]).
    pub fn members(&self, layer: DisplayLayer) -> &[u64] {
        &self.layers[usize::from(layer.0)].ids
    }

    /// The local anims on `layer` (`is_local_anim_id`),
    /// as a set in no particular order.
    pub fn local_members(&self, layer: DisplayLayer) -> &[u64] {
        &self.local_layers[usize::from(layer.0)].ids
    }

    /// Each layer's shared members followed by its local anims.
    fn walk(&self) -> impl Iterator<Item = (DisplayLayer, &[u64])> {
        self.layers
            .iter()
            .zip(&self.local_layers)
            .enumerate()
            .flat_map(|(index, (members, local))| {
                [members.ids.as_slice(), local.ids.as_slice()]
                    .map(|slice| (DisplayLayer(index as u8), slice))
            })
    }

    pub fn layer_of(&self, id: u64) -> Option<DisplayLayer> {
        self.registered
            .get(&id)
            .map(|registration| registration.layer)
    }

    /// Shared submissions occupy increasing odd positions. Local effects
    /// take the intervening even position without advancing the shared
    /// counter. A load restores ties in the saved layer order.
    pub fn submission_order(&self, id: u64) -> Option<u64> {
        let &Registration { layer, index } = self.registered.get(&id)?;
        let layers = if is_local_anim_id(id) {
            &self.local_layers
        } else {
            &self.layers
        };
        layers[usize::from(layer.0)]
            .order
            .get(index as usize)
            .copied()
    }

    /// The sort reads the original submissions directly in registration order.
    pub fn submissions(&self, layer: DisplayLayer) -> (usize, impl Fn(usize) -> (u64, u64) + '_) {
        let index = usize::from(layer.0);
        let shared = &self.layers[index];
        let local = &self.local_layers[index];
        let n = shared.ids.len();
        (n + local.ids.len(), move |at| {
            let (members, i) = if at < n {
                (shared, at)
            } else {
                (local, at - n)
            };
            (members.order[i], members.ids[i])
        })
    }

    /// The place in submission order of a draw made now that no other game
    /// sees: after every shared member submitted so far and before the next
    /// one. Equal places fall to the draws' ids.
    pub fn unshared_order(&self) -> u64 {
        self.submissions.saturating_mul(2)
    }

    /// Every member, layer by layer, each layer as [`Self::members`] followed
    /// by [`Self::local_members`] holds it.
    pub fn ordered_ids(&self) -> impl Iterator<Item = &u64> {
        self.walk().flat_map(|(_, members)| members)
    }

    /// [`Self::ordered_ids`] with each member's layer, for a caller that
    /// would otherwise look every member up in [`Self::layer_of`].
    pub fn members_in_order(&self) -> impl Iterator<Item = (DisplayLayer, u64)> + '_ {
        self.walk()
            .flat_map(|(layer, members)| members.iter().map(move |&id| (layer, id)))
    }

    /// Erase the previous registration before trying to append. Failure
    /// leaves the object unregistered. Simulation walks use swap order,
    /// including when shroud updates remove a member mid-walk. The client
    /// breaks ground ties and sorts other layers by submission order.
    pub fn submit(&mut self, id: u64, layer: Option<DisplayLayer>) -> bool {
        if id == 0 {
            return false;
        }
        self.remove(id);
        let Some(layer) = layer else {
            return false;
        };
        let local = is_local_anim_id(id);
        let members = if local {
            &mut self.local_layers[usize::from(layer.0)]
        } else {
            &mut self.layers[usize::from(layer.0)]
        };
        if members.ids.try_reserve(1).is_err()
            || members.order.try_reserve(1).is_err()
            || self.registered.try_reserve(1).is_err()
        {
            return false;
        }
        let Ok(index) = u32::try_from(members.ids.len()) else {
            return false;
        };
        let order = self.submissions.saturating_mul(2) | u64::from(!local);
        members.ids.push(id);
        members.order.push(order);
        self.registered.insert(id, Registration { layer, index });
        if !local {
            self.submissions += 1;
        }
        true
    }

    /// Submit `id` only when its resolved layer differs from the layer it is
    /// already registered in. Re-submitting an unchanged layer would move the
    /// id to the end of the layer and advance the submission counter, changing
    /// same-layer draw order even though nothing moved.
    pub fn submit_if_layer_changed(&mut self, id: u64, layer: Option<DisplayLayer>) -> bool {
        if layer.is_some() && self.layer_of(id) == layer {
            return false;
        }
        self.submit(id, layer)
    }

    /// The cached layer is a hint. A stale registration still removes
    /// the first matching member from the same shared or local layers.
    pub fn remove(&mut self, id: u64) -> bool {
        let Some(Registration { layer, index }) = self.registered.remove(&id) else {
            return false;
        };
        let layers = if is_local_anim_id(id) {
            &mut self.local_layers
        } else {
            &mut self.layers
        };
        let (mut row, mut at) = (usize::from(layer.0), index as usize);
        if layers[row].ids.get(at) != Some(&id) {
            let Some(found) = layers.iter().enumerate().find_map(|(layer, members)| {
                members
                    .ids
                    .iter()
                    .position(|&member| member == id)
                    .map(|pos| (layer, pos))
            }) else {
                return true;
            };
            (row, at) = found;
        }
        let members = &mut layers[row];
        members.ids.swap_remove(at);
        members.order.swap_remove(at);
        if let Some(&moved) = members.ids.get(at)
            && let Some(registration) = self.registered.get_mut(&moved)
        {
            registration.index = at as u32;
        }
        true
    }

    /// Takes over the submission order of `from`, the layers these were saved
    /// from: a save leaves it out. `false` when the members are not the same.
    pub fn resume_submissions(&mut self, from: &Self) -> bool {
        if self.shared_ids() != from.shared_ids() {
            return false;
        }
        for (members, saved) in self.layers.iter_mut().zip(&from.layers) {
            members.order.clone_from(&saved.order);
        }
        self.submissions = from.submissions;
        true
    }

    fn shared_ids(&self) -> [&[u64]; 5] {
        self.layers.each_ref().map(|members| members.ids.as_slice())
    }

    pub fn fold_hash(&self, hasher: &mut impl Hasher) {
        self.shared_ids().hash(hasher);
    }
}

impl Serialize for DisplayLayers {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.shared_ids().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for DisplayLayers {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let layers = <[Vec<u64>; 5]>::deserialize(deserializer)?;
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        let mut display = Self::default();
        for (layer, ids) in layers.into_iter().enumerate() {
            let members = &mut display.layers[layer];
            members.ids = ids;
            members.order.reserve(members.ids.len());
            for (index, &id) in members.ids.iter().enumerate() {
                let registration = Registration {
                    layer: DisplayLayer(layer as u8),
                    index: u32::try_from(index)
                        .map_err(|_| serde::de::Error::custom("too many display members"))?,
                };
                members.order.push(display.submissions * 2 + 1);
                display.submissions += 1;
                if is_local_anim_id(id) {
                    return Err(serde::de::Error::custom(
                        "local display identity in saved layers",
                    ));
                }
                if id == 0 || display.registered.insert(id, registration).is_some() {
                    return Err(serde::de::Error::custom(
                        "null or duplicate display identity",
                    ));
                }
            }
        }
        Ok(display)
    }
}

#[cfg(all(test, tests_sim_order))]
mod tests {
    use super::*;

    #[test]
    fn loaded_layers_reject_ambiguous_registrations() {
        for layers in [
            [vec![0], vec![], vec![], vec![], vec![]],
            [vec![1], vec![], vec![1], vec![], vec![]],
            [
                vec![],
                vec![super::super::LOCAL_ANIM_ID_BASE],
                vec![],
                vec![],
                vec![],
            ],
        ] {
            let bytes = crate::util::save_codec::serialize(&layers).unwrap();
            assert!(crate::util::save_codec::deserialize::<DisplayLayers>(&bytes).is_err());
        }
    }

    /// The native sequences' memberships: every layer is a set here
    /// ([`DisplayLayers::submit`]), so each layer is compared as one and the
    /// native sort pass changes nothing.
    #[test]
    fn original_registration_and_removal_sequences_keep_native_membership() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(vera20k_util::test_fixture::text(
            "tools/spatial_oracle/crate_ground_membership.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 6);
        for row in rows {
            let case = &row["input"];
            let name = case["name"].as_str().unwrap();
            let mut coords: Vec<[i32; 3]> = case["actors"]
                .as_array()
                .unwrap()
                .iter()
                .map(|actor| {
                    let delta: [i32; 3] = actor["delta"].as_array().map_or([0; 3], |v| {
                        std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
                    });
                    [2688 + delta[0], 2688 + delta[1], delta[2]]
                })
                .collect();
            let mut display = DisplayLayers::default();
            for (step, observed) in case["steps"]
                .as_array()
                .unwrap()
                .iter()
                .zip(row["after_steps"].as_array().unwrap())
            {
                let id = step["actor"].as_u64().map_or(0, |index| index + 1);
                match step["op"].as_str().unwrap() {
                    "submit" => {
                        display.submit(id, Some(DisplayLayer::GROUND));
                    }
                    "remove" => {
                        display.remove(id);
                    }
                    "sort" => {}
                    "coordinates" => {
                        coords[id as usize - 1] =
                            std::array::from_fn(|i| step["xyz"][i].as_i64().unwrap() as i32);
                    }
                    "cached_layer" => {
                        let layer = DisplayLayer::from_index(step["layer"].as_u64().unwrap() as u8)
                            .unwrap();
                        display
                            .registered
                            .insert(id, Registration { layer, index: 0 });
                    }
                    op => panic!("unexpected {op}"),
                }
                let sorted = |members: Vec<u64>| {
                    let mut members = members;
                    members.sort_unstable();
                    members
                };
                let layers: Vec<Vec<u64>> = display
                    .layers
                    .iter()
                    .map(|members| sorted(members.ids.iter().map(|id| id - 1).collect()))
                    .collect();
                let native: Vec<Vec<u64>> = observed["layers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|members| {
                        sorted(
                            members
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|id| id.as_u64().unwrap())
                                .collect(),
                        )
                    })
                    .collect();
                let registered: Vec<i32> = (1..=coords.len() as u64)
                    .map(|id| display.layer_of(id).map_or(-1, |layer| i32::from(layer.0)))
                    .collect();
                assert_eq!(layers, native, "{name}: {step}");
                assert_eq!(
                    serde_json::json!(registered),
                    observed["registered"],
                    "{name}: {step}"
                );
            }
        }
    }

    /// Air swap-removal removes the requested members in O(1) while keeping
    /// the remaining members' submission order intact for presentation.
    #[test]
    fn remove_air_members_preserves_remaining_set_and_submission_order() {
        let mut display = DisplayLayers::default();
        for id in 1..=70 {
            assert!(display.submit(id, Some(DisplayLayer::AIR)));
        }
        let leaving = [70, 65, 64, 33, 32, 1];
        for id in leaving {
            assert!(display.remove(id));
        }
        let staying: Vec<u64> = (1..=70).filter(|id| !leaving.contains(id)).collect();
        let mut by_submission: Vec<(u64, u64)> = display
            .members(DisplayLayer::AIR)
            .iter()
            .map(|&id| (display.submission_order(id).unwrap(), id))
            .collect();
        by_submission.sort_unstable();
        let ordered: Vec<u64> = by_submission.into_iter().map(|(_, id)| id).collect();
        assert_eq!(ordered, staying);
    }

    /// Every layer swaps on removal, so the shared members' order depends on
    /// every removal before it: a local anim (one only this game draws) must
    /// never enter a shared vector, or two games would hold, hash and checksum
    /// their shared members in different orders.
    #[test]
    fn local_anims_never_move_shared_members_on_any_layer() {
        let local = 1 << 56;
        assert!(is_local_anim_id(local));
        for layer in [
            DisplayLayer::UNDERGROUND,
            DisplayLayer::SURFACE,
            DisplayLayer::GROUND,
            DisplayLayer::AIR,
            DisplayLayer::TOP,
        ] {
            let mut here = DisplayLayers::default();
            let mut there = DisplayLayers::default();
            for id in [1, local, 2, 3] {
                here.submit(id, Some(layer));
            }
            for id in [1, 2, 3] {
                there.submit(id, Some(layer));
            }
            assert_eq!(here.local_members(layer), [local]);
            here.remove(local);
            assert!(here.local_members(layer).is_empty());
            assert_eq!(here.members(layer), [1, 2, 3]);
            assert_eq!(here.members(layer), there.members(layer));
        }
    }

    #[test]
    fn restore_preserves_order_and_rebuilds_only_the_lookup() {
        let mut display = DisplayLayers::default();
        for (id, layer) in [
            (3, DisplayLayer::GROUND),
            (1, DisplayLayer::GROUND),
            (4, DisplayLayer::AIR),
            (2, DisplayLayer::TOP),
        ] {
            assert!(display.submit(id, Some(layer)));
        }
        let bytes = crate::util::save_codec::serialize(&display).unwrap();
        let mut restored: DisplayLayers = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(
            restored.ordered_ids().copied().collect::<Vec<_>>(),
            [3, 1, 4, 2]
        );
        // A viewer's jump goes on with the order a save leaves out.
        let mut moved = display.clone();
        assert!(moved.remove(3) && moved.submit(3, Some(DisplayLayer::GROUND)));
        assert!(moved.submit(1, Some(DisplayLayer::GROUND)));
        assert!(moved.submit(3, Some(DisplayLayer::AIR)) && moved.remove(4));
        assert!(
            moved.submit(4, Some(DisplayLayer::AIR)) && moved.submit(3, Some(DisplayLayer::AIR))
        );
        let bytes = crate::util::save_codec::serialize(&moved).unwrap();
        let mut jumped: DisplayLayers = crate::util::save_codec::deserialize(&bytes).unwrap();
        let orders = |display: &DisplayLayers| {
            let next = display.unshared_order();
            ([1, 2, 3, 4].map(|id| display.submission_order(id)), next)
        };
        assert_ne!(orders(&jumped), orders(&moved));
        assert!(jumped.resume_submissions(&moved));
        assert_eq!(orders(&jumped), orders(&moved));
        assert!(!jumped.resume_submissions(&display));
        assert_eq!(orders(&jumped), orders(&moved));

        assert!(restored.remove(3));
        assert!(restored.submit(2, Some(DisplayLayer::GROUND)));
        assert_eq!(restored.members(DisplayLayer::GROUND), [1, 2]);
        assert!(restored.members(DisplayLayer::TOP).is_empty());
        assert!(!restored.submit(1, None));
        assert_eq!(restored.members(DisplayLayer::GROUND), [2]);
        for malformed in [
            "[[],[],[1,1],[],[]]",
            "[[],[],[1],[],[1]]",
            "[[],[],[0],[],[]]",
            "[[],[],[72057594037927936],[],[]]",
        ] {
            assert!(serde_json::from_str::<DisplayLayers>(malformed).is_err());
        }
    }

    /// Over random submits and removals of shared members and local anims, a
    /// save and load among them, every layer holds the exact same member set
    /// as a linear model, every cached slot index stays aligned, and sorting
    /// each layer by `submission_order` matches the model's submission order
    /// (until save/load resets submission order to the saved swap order).
    #[test]
    fn swap_remove_keeps_membership_indices_and_submission_order_across_all_layers() {
        let local = 1_u64 << 56;
        assert!(is_local_anim_id(local));
        let mut display = DisplayLayers::default();
        let mut model: [Vec<u64>; 5] = Default::default();
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut next = |bound: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % bound
        };
        for step in 0..4000 {
            let id = if next(4) == 0 {
                local + next(40)
            } else {
                1 + next(120)
            };
            let submit = next(3) != 0;
            let layer = DisplayLayer::from_index(next(6) as u8);
            if submit {
                display.submit(id, layer);
            } else {
                display.remove(id);
            }
            for members in &mut model {
                if let Some(index) = members.iter().position(|&member| member == id) {
                    members.remove(index);
                }
            }
            if submit && let Some(layer) = layer {
                model[usize::from(layer.0)].push(id);
            }
            if step == 2000 {
                // Only the shared members are saved; after a load, saved swap
                // order becomes the new baseline submission order.
                let bytes = crate::util::save_codec::serialize(&display).unwrap();
                display = crate::util::save_codec::deserialize(&bytes).unwrap();
                for (layer, members) in model.iter_mut().enumerate() {
                    *members = display.layers[layer].ids.clone();
                }
            }
            for (layer, members) in model.iter().enumerate() {
                let mut held: Vec<u64> = display.layers[layer]
                    .ids
                    .iter()
                    .chain(&display.local_layers[layer].ids)
                    .copied()
                    .collect();
                let (count, member) = display.submissions(DisplayLayer(layer as u8));
                assert_eq!(count, held.len());
                for (i, &id) in held.iter().enumerate() {
                    assert_eq!(member(i), (display.submission_order(id).unwrap(), id));
                }
                let mut expected_set = members.clone();
                held.sort_unstable();
                expected_set.sort_unstable();
                assert_eq!(held, expected_set, "step {step}: layer {layer} set");

                // Every cached slot index points directly at its id.
                for (index, &member) in display.layers[layer].ids.iter().enumerate() {
                    let reg = display.registered[&member];
                    assert_eq!(usize::from(reg.layer.0), layer);
                    assert_eq!(reg.index as usize, index);
                }
                for (index, &member) in display.local_layers[layer].ids.iter().enumerate() {
                    let reg = display.registered[&member];
                    assert_eq!(usize::from(reg.layer.0), layer);
                    assert_eq!(reg.index as usize, index);
                }

                // Shared members ordered by submission_order match the model's
                // submission order.
                let expected_shared: Vec<u64> = members
                    .iter()
                    .copied()
                    .filter(|&id| !is_local_anim_id(id))
                    .collect();
                let mut actual_shared: Vec<(u64, u64)> = display.layers[layer]
                    .ids
                    .iter()
                    .map(|&id| (display.submission_order(id).unwrap(), id))
                    .collect();
                actual_shared.sort_unstable();
                let actual_shared: Vec<u64> = actual_shared.into_iter().map(|(_, id)| id).collect();
                assert_eq!(
                    actual_shared, expected_shared,
                    "step {step}: layer {layer} shared submission order"
                );
            }
        }
    }
}
