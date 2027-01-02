// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! A NavCom-family pointer: NavCom (`Foot+0x5A4`), its auxiliary slot
//! (`+0x5A0`), SuspendedNavCom (`+0x5A8`) and the NavQueue and navigation-list
//! entries.
//!
//! In gamemd each is an untagged `AbstractClass*`. The Foot setter
//! (`FootClass::Set_Destination_Internal @ 0x004D94B0`) stores its argument
//! as given (`0x004D9510`), and readers ask the pointee for its kind or
//! compare pointers: `AircraftClass::Mission_Enter @ 0x00419C80` compares
//! NavCom with `+0x6CC` (`0x00419D25`) and calls NavCom's What_Am_I
//! (virtual `+0x2C`, `0x00419D2F`) to test for a Building (6).
//!
//! So there is one representation per pointee kind. A Cell is named by its
//! cell. An Object, a Techno or a Terrain, is named by its stable ID; every
//! object store draws from one ID namespace (`Simulation::allocate_stable_id`,
//! and snapshot restore rejects an ID that two registries claim), so the ID
//! alone says which store holds the object and what kind it is.
//!
//! Derived coordinate equality compares cells by coordinates. Consumers that
//! require native allocation identity (including Aircraft AI's dummy clear)
//! use `TargetKind::cell_identity` after conversion; see the remaining
//! `Per_Cell_Process` residual in `movement::per_cell`.

/// A NavCom-family pointer, named by a cell or an object stable ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum NavTargetRef {
    /// A `CellClass*`, by its cell.
    Cell { rx: u16, ry: u16 },
    /// An `ObjectClass*`, by stable ID: a Techno in the entity store or a
    /// Terrain object.
    Object { id: u64 },
    /// Explicit bridge destinations survive suspension, re-paths and saves.
    Deck { rx: u16, ry: u16, level: i16 },
}

impl NavTargetRef {
    pub fn cell(rx: u16, ry: u16) -> Self {
        Self::Cell { rx, ry }
    }

    pub fn deck_level_at(self, cell: (u16, u16)) -> Option<i16> {
        match self {
            Self::Deck { rx, ry, level } if cell == (rx, ry) => Some(level),
            _ => None,
        }
    }

    pub fn reached_cell(self, cell: (u16, u16), level: i16, on_bridge: bool) -> bool {
        match self {
            Self::Cell { rx, ry } => cell == (rx, ry),
            Self::Deck { .. } => on_bridge && self.deck_level_at(cell) == Some(level),
            Self::Object { .. } => false,
        }
    }

    pub fn object(id: u64) -> Self {
        Self::Object { id }
    }

    /// Compare retained Abstract pointers without querying or restamping Map.
    /// Distinct missing-coordinate tokens name the one CellClass Dummy;
    /// packed fixed-stride aliases also name the same allocated Cell.
    pub fn same_pointer(
        self,
        other: Self,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) -> bool {
        match (self, other, terrain) {
            (Self::Cell { rx: ax, ry: ay }, Self::Cell { rx: bx, ry: by }, Some(terrain)) => {
                terrain.native_fixed_cell_index(ax as i16, ay as i16)
                    == terrain.native_fixed_cell_index(bx as i16, by as i16)
            }
            _ => self == other,
        }
    }

    /// The object this names; a Cell names none.
    pub const fn object_id(self) -> Option<u64> {
        match self {
            Self::Object { id } => Some(id),
            Self::Cell { .. } | Self::Deck { .. } => None,
        }
    }
}

impl From<crate::sim::combat::TargetKind> for NavTargetRef {
    fn from(target: crate::sim::combat::TargetKind) -> Self {
        match target {
            crate::sim::combat::TargetKind::Entity(id) => Self::Object { id },
            crate::sim::combat::TargetKind::Cell(rx, ry) => Self::cell(rx, ry),
        }
    }
}

impl From<NavTargetRef> for crate::sim::combat::TargetKind {
    fn from(target: NavTargetRef) -> Self {
        match target {
            NavTargetRef::Cell { rx, ry } | NavTargetRef::Deck { rx, ry, .. } => Self::Cell(rx, ry),
            NavTargetRef::Object { id } => Self::Entity(id),
        }
    }
}
