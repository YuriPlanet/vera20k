// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! The static-sound node of a save (`SavedStaticSound`), which the client's
//! audio writes and reads back: plain data kept in `vera20k-sim-world` so the
//! audio crate does not depend on the simulation runtime.

use serde::{Deserialize, Serialize};

/// One node of `VocClass::SaveStaticSounds @ 0x00751620`: the sound and the
/// Coord of a retained `VocClass::PlayAtCoord @ 0x00750E20` request. Native
/// writes the sound's vector index; VERA carries its canonical name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedStaticSound {
    pub sound_id: String,
    /// Signed native XYZ in leptons (node `+0x20..+0x28`).
    pub coordinate: [i32; 3],
}
