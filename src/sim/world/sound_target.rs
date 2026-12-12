// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Where a map-authored sound plays (`TriggerSoundTarget`): plain data the
//! simulation's sound events carry and the client's audio reads, kept in
//! `vera20k-sim-world` so the audio crate does not depend on the simulation
//! runtime.

use crate::sim::components::DriveCoord;

/// The native playback destination for a map-authored sound reference.
#[derive(Debug, Clone)]
pub enum TriggerSoundTarget {
    Centered,
    Eva,
    Coordinate {
        coordinate: DriveCoord,
        flags: u32,
    },
    Object {
        owner: u64,
        world: crate::sim::anim_class::AnimWorldCoord,
    },
}
