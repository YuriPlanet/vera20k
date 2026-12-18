//! A bunker's occupant and an occupant's bunker link, which
//! `docking::bunker_link` writes.

/// The installed unit side of the tank-bunker reciprocal link. Distinct from
/// `PassengerRole` cargo: a bunker is a single reciprocal link, never cargo.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum BunkerLink {
    /// Not installed in a bunker; an approach is held by radio contacts.
    #[default]
    None,
    /// Installed inside bunker `id` (reciprocal of the building's occupant).
    Installed(u64),
}

impl BunkerLink {
    /// The bunker this unit is installed in, if any.
    pub fn installed_in(self) -> Option<u64> {
        match self {
            BunkerLink::Installed(id) => Some(id),
            _ => None,
        }
    }
}

/// Both ends of the tank-bunker reciprocal link:
/// - `occupant`: the unit installed in a `Bunker=yes` building. It mirrors
///   the live `BuildingClass+0x2E4` role for tank bunkers: an empty bunker
///   can be skipped by the NumberImpassableRows helper, while an occupied
///   bunker remains a normal building blocker.
/// - `link`: the installed unit side ([`BunkerLink`]).
///
/// `docking::bunker_link`'s install, break and release helpers write both.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BunkerLinks {
    #[serde(default)]
    occupant: Option<u64>,
    #[serde(default)]
    link: BunkerLink,
}

pub const DEFAULT_BUNKER_LINKS: BunkerLinks = BunkerLinks {
    occupant: None,
    link: BunkerLink::None,
};

impl crate::util::sparse::SparseDefault for BunkerLinks {
    fn sparse_default() -> &'static Self {
        &DEFAULT_BUNKER_LINKS
    }
}

impl BunkerLinks {
    /// The building side of an install: the unit now inside (`+0x2E4`).
    pub fn admit_occupant(&mut self, unit: u64) {
        self.occupant = Some(unit);
    }

    /// The building side of a release or break: no unit inside.
    pub fn release_occupant(&mut self) {
        self.occupant = None;
    }

    /// The unit side of an install: inside bunker `building`.
    pub fn install_in(&mut self, building: u64) {
        self.link = BunkerLink::Installed(building);
    }

    /// The unit side of a release or break: in no bunker.
    pub fn leave_bunker(&mut self) {
        self.link = BunkerLink::None;
    }

    /// The unit installed in this bunker.
    pub const fn occupant(self) -> Option<u64> {
        self.occupant
    }

    /// This unit's link to a bunker.
    pub const fn link(self) -> BunkerLink {
        self.link
    }

    /// Install a fixture's occupant.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bunker_occupant_for_test(&mut self, occupant: Option<u64>) {
        self.occupant = occupant;
    }

    /// Install a fixture's link.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bunker_link_for_test(&mut self, link: BunkerLink) {
        self.link = link;
    }
}
