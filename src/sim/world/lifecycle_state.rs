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
/// `world::lifecycle` writes InLimbo and IsAlive: its Reveal, Limbo, UnInit
/// and building detach. PostMortem and a sinking ship restore IsAlive
/// ([`Self::restore_alive`]), and the ObjectClass constructor sets both
/// (`0x005F392A`, `0x005F3930`, [`Self::reset_constructed`]).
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

    /// Limbo's store of InLimbo (`0x005F4E9E`), and Reveal's return to limbo
    /// when its Mark fails, in `world::lifecycle`.
    pub fn enter_limbo(&mut self) {
        self.in_limbo = true;
    }

    /// Unlimbo's clear of InLimbo (`0x005F4F4E`), which Reveal also makes,
    /// in `world::lifecycle`.
    pub fn leave_limbo(&mut self) {
        self.in_limbo = false;
    }

    /// UnInit's clear of IsAlive (`0x005F6625`), in `world::lifecycle`.
    pub fn clear_alive(&mut self) {
        self.object_alive = false;
    }

    /// Replace InLimbo, answering the old byte: a building detach raises it
    /// around its callbacks and puts it back (`world::lifecycle::limbo`).
    pub fn replace_in_limbo(&mut self, in_limbo: bool) -> bool {
        std::mem::replace(&mut self.in_limbo, in_limbo)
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

/// Two type facts the removal paths read, copied onto the object:
/// - `ObjectClass::Limbo` (`0x005F4D30`) dirties the AlphaImage-sized rect
///   around GetCoords when the type's AlphaImage (`+0xAC`) loaded
///   (`LifecycleOutput::DirtyTacticalRect`). No production path sets the
///   fact: that rect only clears the object's glow, and the tactical A plane
///   redraws whenever its glow list changes (`alpha_shape`).
/// - `Occupier=`, which `FootClass::PointerExpired` (`0x004D9960`) tests to
///   keep a capturing infantryman's NavCom on an expiring target.
///   Construction stamps it ([`Self::stamp_occupier`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RemovalFacts {
    #[serde(default)]
    dirty_rect_eligible: bool,
    #[serde(default)]
    occupier: bool,
}

impl RemovalFacts {
    /// Limbo dirties the object's rect.
    pub const fn dirty_rect_eligible(self) -> bool {
        self.dirty_rect_eligible
    }

    /// `Occupier=`.
    pub const fn occupier(self) -> bool {
        self.occupier
    }

    /// Construction's copy of `Occupier=`.
    pub fn stamp_occupier(&mut self, occupier: bool) {
        self.occupier = occupier;
    }

    /// Install a fixture's dirty-rect fact.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_dirty_rect_eligible_for_test(&mut self, value: bool) {
        self.dirty_rect_eligible = value;
    }

    /// Install a fixture's `Occupier=`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_occupier_for_test(&mut self, value: bool) {
        self.occupier = value;
    }
}

/// Client-relative Techno discovery history, native +41A/+41B/+41C.
/// Constructor6F2FB5..6F2FC1 clears all three; InitManagers6F3F40 and
/// ChangeOwner70173B classify only the current owner. Discovery6F4960 and
/// Conceal6F4A40 and the silent70D990 shroud probe own the retained
/// observations. Infantry raw Save/Load
/// preserves the bytes: never reconstruct them from the restored owner.
/// Native peer CRC64DAB0 omits these actual-client bytes. In a VERA network
/// world the same owner also retains each represented human's admission and
/// the nonhuman receiver history. Those canonical fields affect shared sight
/// and discovery callbacks and therefore DO enter the shared Rust hash.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TechnoDiscoveryHistory {
    /// `+0x41A`: the current house owns the object.
    owned_by_current_house: bool,
    /// `+0x41B`: the current house has discovered it.
    discovered_by_current_house: bool,
    /// `+0x41C`: a single historical byte for all other receiver houses, not
    /// a house set.
    discovered_by_other_house: bool,
    /// LAN/WOL +41B for every represented human, in immutable human House
    /// registration order. Admission bounds the match to30 humans, fitting32
    /// bits without per-object allocations; these are not raw interner IDs.
    #[serde(default)]
    network_human_discovery: u32,
    /// Canonical nonhuman callback admission, independent of actual-local41C.
    #[serde(default)]
    network_other_discovery: bool,
}

impl TechnoDiscoveryHistory {
    /// Discovery (`0x006F4960`) and the silent shroud probe (`0x0070D990`)
    /// mark the current house's discovery (`+0x41B`).
    pub fn discover_by_current_house(&mut self) {
        self.discovered_by_current_house = true;
    }

    /// Discovery marks another house's discovery (`+0x41C`).
    pub fn discover_by_other_house(&mut self) {
        self.discovered_by_other_house = true;
    }

    /// A network world admits these represented humans' views.
    pub fn admit_network_views(&mut self, views: u32) {
        self.network_human_discovery |= views;
    }

    /// A network world's nonhuman receiver discovered the object.
    pub fn discover_by_network_other(&mut self) {
        self.network_other_discovery = true;
    }

    /// `network_human_discovery`.
    pub fn network_human_discovery(&self) -> u32 {
        self.network_human_discovery
    }

    /// `network_other_discovery`.
    pub fn network_other_discovery(&self) -> bool {
        self.network_other_discovery
    }

    /// `+0x41A`.
    pub const fn owned_by_current_house(self) -> bool {
        self.owned_by_current_house
    }

    /// `+0x41B`.
    pub const fn discovered_by_current_house(self) -> bool {
        self.discovered_by_current_house
    }

    /// `+0x41C`, which Discovery and Conceal read.
    pub const fn discovered_by_other_house(self) -> bool {
        self.discovered_by_other_house
    }

    /// VERA watching: this process's own bytes rebuilt for a newly followed
    /// human from the history every peer keeps. `view` is that human's bit
    /// in `network_human_discovery`; the House left behind becomes another
    /// receiver.
    pub fn follow_view(&mut self, owned: bool, view: u32) {
        self.owned_by_current_house = owned;
        self.discovered_by_current_house = self.network_human_discovery & view != 0;
        self.discovered_by_other_house |= self.network_human_discovery & !view != 0;
    }

    pub fn clear_current_discovery(&mut self) {
        self.discovered_by_current_house = false;
        // A shared lifecycle clear executes in every represented native view.
        // Preserve the independent other-receiver history, as native preserves41C.
        self.network_human_discovery = 0;
    }

    pub fn hash_network(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        b"network-discovery-v1".hash(hasher);
        self.network_human_discovery.hash(hasher);
        self.network_other_discovery.hash(hasher);
    }

    /// InitManagers (`0x006F3F40`) and ChangeOwner (`0x0070173B..0x00701751`)
    /// classify only the owner byte.
    pub fn classify_owner(&mut self, owned_by_current_house: bool) {
        self.owned_by_current_house = owned_by_current_house;
    }

    /// Install a fixture's owner byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owned_by_current_house_for_test(&mut self, owned: bool) {
        self.owned_by_current_house = owned;
    }

    /// Install a fixture's current-house discovered byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_discovered_by_current_house_for_test(&mut self, discovered: bool) {
        self.discovered_by_current_house = discovered;
    }

    /// Install a fixture's other-house discovered byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_discovered_by_other_house_for_test(&mut self, discovered: bool) {
        self.discovered_by_other_house = discovered;
    }

    /// A fixture's three bytes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        owned_by_current_house: bool,
        discovered_by_current_house: bool,
        discovered_by_other_house: bool,
    ) -> Self {
        Self {
            owned_by_current_house,
            discovered_by_current_house,
            discovered_by_other_house,
            network_human_discovery: 0,
            network_other_discovery: false,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl TechnoDiscoveryHistory {
    /// Install a fixture's represented-human discovery bits.
    pub fn set_network_human_discovery_for_test(&mut self, views: u32) {
        self.network_human_discovery = views;
    }
}

/// A building's `HasSpotlight=` fact and its owned `BuildingLightClass`.
/// Construction copies the fact, and a later Unlimbo recreates the light from
/// the copy ([`Self::stamp`]). `BuildingClass::Unlimbo @
/// 0x00441187` constructs the light after placement succeeds and
/// `BuildingClass::Limbo @ 0x00445D81` UnInits it before the remaining
/// building-count and base-node teardown, and the frame's drain deletes it;
/// the building owns one only while placed with `HasSpotlight=yes`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingLight {
    spotlight_capable: bool,
    light: Option<u64>,
}

impl BuildingLight {
    pub fn stamp(&mut self, has_spotlight: bool) {
        self.spotlight_capable = has_spotlight;
    }
    pub const fn spotlight_capable(self) -> bool {
        self.spotlight_capable
    }
    pub const fn light(self) -> Option<u64> {
        self.light
    }
    pub fn attach(&mut self, id: u64, _: crate::sim::authority_tokens::NameNote) {
        self.light = Some(id);
    }
    pub fn take(&mut self) -> Option<u64> {
        self.light.take()
    }
}
