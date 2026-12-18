//! State that `world::sinking` owns.

/// Techno constructor6F2F2B/6F2F31 initializes both bytes to zero. Kept
/// separate from Foot+425/+426 (`GameEntity::crashing` and its sound edge).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SinkingState {
    active: bool,
    sound_edge_seen: bool,
    /// Sinking through broken ice (Firestorm 2.0 Unit+0x1F4, docs/en/ts-ice.md):
    /// Unit AI drifts the hull down instead of the ship sink's fall.
    ice: bool,
}

/// `ice` joins the hash only when set, so a game without ice hashes as before.
impl std::hash::Hash for SinkingState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.active.hash(state);
        self.sound_edge_seen.hash(state);
        if self.ice {
            self.ice.hash(state);
        }
    }
}

impl SinkingState {
    /// Install a fixture's sinking latch.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_active_for_test(&mut self, active: bool) {
        self.active = active;
    }

    /// Install a fixture's observed sound edge.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sound_edge_seen_for_test(&mut self, seen: bool) {
        self.sound_edge_seen = seen;
    }

    /// The object starts to sink (`+0x3CD`).
    pub fn start(&mut self) {
        self.active = true;
    }

    /// The object sinks through ice.
    pub fn start_on_ice(&mut self) {
        self.active = true;
        self.ice = true;
    }

    /// The sound edge observes the sinking state.
    pub fn note_sound_edge(&mut self, active: bool) {
        self.sound_edge_seen = active;
    }

    /// Not sinking, and no edge seen. Equal to the `Default` value.
    pub const AFLOAT: Self = Self {
        active: false,
        sound_edge_seen: false,
        ice: false,
    };

    pub fn is_active(self) -> bool {
        self.active
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn active_for_test() -> Self {
        Self {
            active: true,
            sound_edge_seen: true,
            ice: false,
        }
    }

    /// Whether `Simulation::sinking_edge_sounds` has an unobserved transition
    /// to emit or latch this frame.
    pub const fn sound_edge_pending(self) -> bool {
        self.active != self.sound_edge_seen
    }

    pub fn is_default(self) -> bool {
        self == Self::default()
    }

    pub fn sound_edge_seen(self) -> bool {
        self.sound_edge_seen
    }

    /// The object sinks through ice.
    pub fn is_ice(self) -> bool {
        self.ice
    }
}
