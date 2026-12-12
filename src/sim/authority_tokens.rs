//! Zero-sized capability tokens shared across entity columns and component
//! owners in `vera20k-sim-world` and higher simulation crates.

/// Leave to store an object's id in a field `Simulation::entity_expiry_holds`
/// reads (sim-scale; results unchanged). Only `GameEntity::note_names` makes
/// one, and it notes its entity, so the pointer-expiry index re-reads the
/// entities that may have come to name an object and no others.
#[derive(Clone, Copy)]
pub struct NameNote(());

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Test builds: how many notes fixtures took ([`NameNote::fixture`]).
    static FIXTURE_NAMES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl NameNote {
    /// Issued by `GameEntity::note_names` after marking the entity's names
    /// unread for the pointer-expiry index.
    #[inline]
    pub const fn from_entity_note() -> Self {
        Self(())
    }

    /// Test builds: a note for a fixture's write, which holds only the
    /// field and cannot note its entity. The pointer-expiry index re-reads
    /// every entity at its next refresh ([`Self::fixture_notes`]).
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture() -> Self {
        FIXTURE_NAMES.with(|count| count.set(count.get() + 1));
        Self(())
    }

    /// Test builds: how many fixture notes this thread has taken.
    #[cfg(any(test, feature = "test-support"))]
    pub fn fixture_notes() -> u64 {
        FIXTURE_NAMES.with(std::cell::Cell::get)
    }
}

/// Authorizes a live indexed-owner write through `EntityStore`.
#[derive(Clone, Copy)]
pub struct OwnerChangeAuthority(());

impl OwnerChangeAuthority {
    #[inline]
    pub const fn issue() -> Self {
        Self(())
    }
}

/// Authorizes writing an entity's AircraftTracker membership through `EntityStore`.
#[derive(Clone, Copy)]
pub struct AirMembershipAuthority(());

impl AirMembershipAuthority {
    #[inline]
    pub const fn issue() -> Self {
        Self(())
    }
}

/// Authorizes storing an Anim in a field `GameEntity::held_anims` names, so
/// the anim-holder index notes the holder.
#[derive(Clone, Copy)]
pub struct AnimHolderAuthority(());

impl AnimHolderAuthority {
    #[inline]
    pub const fn issue() -> Self {
        Self(())
    }
}

/// Authorizes reading and clearing an entity's unread-names marker through `EntityStore`.
#[derive(Clone, Copy)]
pub struct UnreadNamesAuthority(());

impl UnreadNamesAuthority {
    #[inline]
    pub const fn issue() -> Self {
        Self(())
    }
}
