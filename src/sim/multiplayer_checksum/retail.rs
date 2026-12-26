// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The retail multiplayer checksum's fold (`RetailChecksumAccumulator`) and
//! the object record it folds (`ChecksumObject`). Plain arithmetic, kept in
//! `vera20k-sim-command` so the network transport folds its packets with it
//! without depending on the simulation world or runtime; the world's checksum
//! passes stay in `sim::multiplayer_checksum`.

use crate::util::direction_tables::round_facing16_to_8;

/// `AnimClass` WhatAmI.
pub const RTTI_ANIM: i32 = 4;

/// The id a LAN or online MoveFlash takes (`FootClass::ClickedAction_Cell`,
/// `0x004D7F42`), which `0x0064DAB0` skips with its Anim RTTI.
pub const SYNC_EXEMPT_ANIM_ID: i32 = -2;

/// One ObjectClass entry as seen by a display-layer checksum pass.
///
/// `native_unique_id` matters only for AnimClass: the multiplayer-only
/// click-feedback sentinel is skipped in both the display and LogicClass folds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChecksumObject {
    pub world_x: i32,
    pub world_y: i32,
    pub what_am_i: i32,
    pub native_unique_id: i32,
}

impl ChecksumObject {
    pub const fn new(world_x: i32, world_y: i32, what_am_i: i32, native_unique_id: i32) -> Self {
        Self {
            world_x,
            world_y,
            what_am_i,
            native_unique_id,
        }
    }

    #[inline]
    const fn is_sync_exempt(self) -> bool {
        self.what_am_i == RTTI_ANIM && self.native_unique_id == SYNC_EXEMPT_ANIM_ID
    }
}

/// Exact 32-bit fold used by the active multiplayer checksum.
///
/// Every input is folded as `rotate_left(acc, 1) + value`, with 32-bit wrapping.
/// Methods are split by native surface so callers cannot accidentally omit the
/// facing terms from the three class-array passes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RetailChecksumAccumulator {
    value: u32,
}

impl RetailChecksumAccumulator {
    pub const fn new() -> Self {
        Self { value: 0 }
    }

    /// Continue a fold from the value an earlier pass left.
    pub const fn from_value(value: u32) -> Self {
        Self { value }
    }

    #[inline]
    pub const fn value(self) -> u32 {
        self.value
    }

    #[inline]
    pub fn fold_value(&mut self, value: u32) {
        self.value = self.value.rotate_left(1).wrapping_add(value);
    }

    #[inline]
    pub fn fold_infantry(&mut self, world_x: i32, world_y: i32, primary_facing: u16) {
        let term = coordinate_term(world_x, world_y)
            .wrapping_add(u32::from(round_facing16_to_8(primary_facing)));
        self.fold_value(term);
    }

    #[inline]
    pub fn fold_unit(
        &mut self,
        world_x: i32,
        world_y: i32,
        primary_facing: u16,
        secondary_facing: u16,
    ) {
        let term = coordinate_term(world_x, world_y)
            .wrapping_add(u32::from(round_facing16_to_8(primary_facing)))
            .wrapping_add(u32::from(round_facing16_to_8(secondary_facing)));
        self.fold_value(term);
    }

    #[inline]
    pub fn fold_building(&mut self, world_x: i32, world_y: i32, primary_facing: u16) {
        let term = coordinate_term(world_x, world_y)
            .wrapping_add(u32::from(round_facing16_to_8(primary_facing)));
        self.fold_value(term);
    }

    #[inline]
    pub fn fold_house(&mut self, map_is_clear: u8) {
        self.fold_value(u32::from(map_is_clear));
    }

    #[inline]
    pub fn fold_object(&mut self, object: ChecksumObject) {
        if object.is_sync_exempt() {
            return;
        }
        let term =
            coordinate_term(object.world_x, object.world_y).wrapping_add(object.what_am_i as u32);
        self.fold_value(term);
    }
}

#[inline]
fn coordinate_term(world_x: i32, world_y: i32) -> u32 {
    let x = world_x / 10;
    let y = world_y / 10;
    (x as u32).wrapping_add((y as u32).wrapping_mul(0x1_0000))
}

#[cfg(all(test, tests_sim_command))]
mod tests {
    use super::{ChecksumObject, RetailChecksumAccumulator};
    use crate::util::direction_tables::round_facing16_to_8;

    #[test]
    fn representative_fold_matches_the_native_32_bit_trace() {
        let mut checksum = RetailChecksumAccumulator::new();
        checksum.fold_infantry(125, 245, 0x3f80);
        checksum.fold_unit(-125, 305, 0x8000, 0xffff);
        checksum.fold_building(999, -101, 0x0100);
        checksum.fold_house(1);
        checksum.fold_object(ChecksumObject::new(321, 654, 6, 17));

        assert_eq!(checksum.value(), 0x0289_0a18);
    }

    #[test]
    fn rotate_carry_negative_division_and_facing_rounding_are_exact() {
        let mut checksum = RetailChecksumAccumulator::new();
        checksum.fold_value(0x8000_0000);
        checksum.fold_value(0);
        assert_eq!(checksum.value(), 1, "fold is rotate-left, not shift-left");

        let mut negative = RetailChecksumAccumulator::new();
        negative.fold_object(ChecksumObject::new(-19, -19, 1, 9));
        assert_eq!(
            negative.value(),
            // The truncated coordinate term is -65537; WhatAmI(1) joins it.
            0xffff_0000,
            "signed division truncates toward zero before wrapping"
        );

        assert_eq!(round_facing16_to_8(0x007f), 0);
        assert_eq!(round_facing16_to_8(0x0080), 1);
        assert_eq!(round_facing16_to_8(0xffff), 0);
    }
}
