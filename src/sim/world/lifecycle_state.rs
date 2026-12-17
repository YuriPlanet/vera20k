//! The ObjectClass lifecycle bytes and the VERA dying mark, which
//! `world::lifecycle` writes.

/// Independent ObjectClass lifecycle facts.
///
/// These bytes deliberately do not derive from health, store presence, cell
/// occupancy, LogicVector membership, or the Rust death-sequence state. Active
/// gamemd keeps those concerns independent, including alive objects that are in
/// limbo, active objects that are temporarily off-cell, and dead-limbo objects
/// that remain resolvable until the pending-delete drain.
///
/// Only `world::lifecycle` writes IsAlive and InLimbo: its Reveal, Limbo and
/// UnInit, through [`Self::enter_limbo`], [`Self::leave_limbo`] and
/// [`Self::clear_alive`]. The
/// ObjectClass constructor sets both (`0x005F392A`, `0x005F3930`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ObjectLifecycle {
    /// `ObjectClass+0x90`, IsAlive. UnInit clears it (`0x005F6625`).
    object_alive: bool,
    /// `ObjectClass+0x81`, InLimbo: Limbo sets it (`0x005F4E9E`) and Unlimbo
    /// clears it (`0x005F4F4E`). Independent of LogicVector membership.
    in_limbo: bool,
    /// `ObjectClass+0x74`, Marked: whether Mark/cell-list insertion owns cell
    /// membership. `ObjectClass::Mark` stores it (`0x005F58F7`, `0x005F5913`)
    /// through `movement::foot_mark`, whose
    /// `ObjectSubstrate::replace_foot_marked_byte` also saves, clears and restores
    /// it around the locomotors' setters.
    cell_marked: bool,
}

impl Default for ObjectLifecycle {
    fn default() -> Self {
        Self {
            object_alive: true,
            in_limbo: true,
            cell_marked: false,
        }
    }
}

impl ObjectLifecycle {
    /// Whether Mark/cell-list insertion currently owns cell membership.
    pub const fn cell_marked(self) -> bool {
        self.cell_marked
    }

    /// `ObjectClass::Mark` (`0x005F5850`) DOWN's admission: a Limbo (`+0x81`)
    /// or already marked (`+0x74`) object is refused; otherwise `+0x74` is
    /// stored (`0x005F58F7`).
    pub fn admit_mark_down(&mut self) -> bool {
        if self.in_limbo() || self.cell_marked {
            return false;
        }
        self.cell_marked = true;
        true
    }

    /// Mark(UP)'s admission: a Limbo or unmarked object is refused; otherwise
    /// `+0x74` is cleared (`0x005F5913`).
    pub fn admit_mark_up(&mut self) -> bool {
        if self.in_limbo() || !self.cell_marked {
            return false;
        }
        self.cell_marked = false;
        true
    }

    /// Mark DOWN's store of `+0x74` (`0x005F58F7`) for
    /// `world::lifecycle::placement`, which has admitted it itself.
    pub fn mark_cell(&mut self) {
        self.cell_marked = true;
    }

    /// Mark UP's clear of `+0x74` (`0x005F5913`) for
    /// `world::lifecycle::placement`, which has admitted it itself.
    pub fn unmark_cell(&mut self) {
        self.cell_marked = false;
    }

    /// Limbo's store of InLimbo (`0x005F4E9E`). Only `world::lifecycle`
    /// calls it.
    pub fn enter_limbo(&mut self) {
        self.in_limbo = true;
    }

    /// Unlimbo's clear of InLimbo (`0x005F4F4E`), which Reveal also makes.
    /// Only `world::lifecycle` calls it.
    pub fn leave_limbo(&mut self) {
        self.in_limbo = false;
    }

    /// UnInit's clear of IsAlive (`0x005F6625`). Only `world::lifecycle`
    /// writes it.
    pub fn clear_alive(&mut self) {
        self.object_alive = false;
    }

    /// Replace `+0x74` without Mark's callbacks, answering the old value.
    pub fn replace_cell_marked(&mut self, marked: bool) -> bool {
        std::mem::replace(&mut self.cell_marked, marked)
    }

    /// A fixture's marked byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cell_marked_for_test(&mut self, marked: bool) {
        self.cell_marked = marked;
    }

    /// `ObjectClass+0x90`, IsAlive.
    pub const fn object_alive(self) -> bool {
        self.object_alive
    }

    /// `ObjectClass+0x81`, InLimbo.
    pub const fn in_limbo(self) -> bool {
        self.in_limbo
    }

    /// The constructor's facts for a newly built object: alive and in limbo
    /// (`0x005F392A`, `0x005F3930`), and not Marked (`0x005F394B`).
    pub fn reset_constructed(&mut self) {
        self.object_alive = true;
        self.in_limbo = true;
        self.cell_marked = false;
    }

    /// IsAlive set again on an object that took a lethal hit: PostMortem's
    /// restore (`0x00701F60`) and a ship that starts sinking (Unit
    /// `0x00737E4A`). Each also stores Health 1.
    pub fn restore_alive(&mut self) {
        self.object_alive = true;
    }

    /// Install a fixture's IsAlive.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_object_alive_for_test(&mut self, alive: bool) {
        self.object_alive = alive;
    }

    /// Install a fixture's InLimbo.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_limbo_for_test(&mut self, in_limbo: bool) {
        self.in_limbo = in_limbo;
    }
}

/// The dying mark: an object on the VERA-only SHP death sequence of a
/// non-Infantry object (`combat::world_receiver`), or past its UnInit until
/// the pending delete drains it. VERA-only: native has no such field. Native
/// UnInit (`ObjectClass::UnInit @ 0x005F65F0`) clears IsAlive (`+0x90`),
/// which VERA's UnInit clears as well; native has no SHP death sequence.
///
/// An infantryman's death sets no mark: his corpse keeps IsAlive at Health 0
/// and goes on through his ordinary visit (`world::infantry_death`).
///
/// Writers: [`Self::begin`] (the receiver's SHP death and UnInit) and
/// [`Self::restore`] (PostMortem).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerminalLifetime {
    dying: bool,
}

impl TerminalLifetime {
    /// The object is on its SHP death sequence or past its UnInit.
    pub const fn is_dying(self) -> bool {
        self.dying
    }

    /// Mark the object dying: a non-Infantry SHP death sequence, or UnInit.
    pub fn begin(&mut self) {
        self.dying = true;
    }

    /// PostMortem's restore (`0x00701F60`): alive again at Health 1.
    pub fn restore(&mut self) {
        self.dying = false;
    }

    /// Install a fixture's dying mark.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_dying_for_test(&mut self, dying: bool) {
        self.dying = dying;
    }
}
