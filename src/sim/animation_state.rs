//! The Foot body-animation counter and the Unit firing and death counters,
//! which `animation` advances.

use crate::rules::animation_sequence::SequenceKind;
use crate::rules::animation_sequence::{LoopMode, SequenceDef};

/// `FootClass+0x538`, the persistent body-animation counter. Unit SHP and
/// Unit/Aircraft voxel drawing reduce it against the selected model's frame count.
/// MoveSound also consumes its delta; this is serialized and hashed state. It
/// advances on absolute binary-frame cadence in `FootClass::AI`
/// (`0x004DA886..0x004DAA01`, `animation::tick_foot_body_frame_counter`) and never
/// resets on a visual transition or deployment. It is a native dword, so the
/// increment wraps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct BodyFrameCounter {
    value: u32,
}

impl BodyFrameCounter {
    /// The counter.
    pub const fn get(self) -> u32 {
        self.value
    }

    /// `FootClass::AI`'s increment.
    pub fn advance(&mut self) {
        self.value = self.value.wrapping_add(1);
    }

    /// Install a fixture's counter.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: u32) {
        self.value = value;
    }
}

/// UnitClass+6C0. Original7353E0 constructs -1; successful Unit741421
/// seeds the signed-byte ART FiringFrames countdown. Unit7363C9 advances it
/// before Foot AI. A limboed parasite has no Logic visit and retains the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnitFiringCounter {
    value: i32,
}

impl Default for UnitFiringCounter {
    fn default() -> Self {
        Self { value: -1 }
    }
}

impl UnitFiringCounter {
    /// Native signed countdown; -1 selects the non-firing body branch.
    pub const fn get(self) -> i32 {
        self.value
    }

    pub fn advance(&mut self) {
        self.value = self.value.wrapping_sub(1).max(-1);
    }

    /// Seed the countdown from the art's signed-byte `FiringFrames=`: a
    /// positive count starts it at `2 * FiringFrames - 1`; otherwise it
    /// stays as it is. `animation::commit_unit_firing_counter` calls it.
    pub fn seed(&mut self, firing_frames: i8) {
        if firing_frames > 0 {
            self.value = i32::from(firing_frames) * 2 - 1;
        }
    }

    /// Whether the countdown moves: every value but the resting -1, which
    /// `animation::tick_unit_firing_counter` leaves as it is.
    pub const fn counting(self) -> bool {
        self.value != -1
    }

    #[cfg(any(test, feature = "test-support"))]
    /// Install an original comparison or persistence fixture's raw counter.
    pub fn set_for_test(&mut self, value: i32) {
        self.value = value;
    }
}

/// UnitClass+6D8, the art `DeathFrames=` counter. The constructor stores -1
/// (`0x00735416`); a lethal hit on a type with `DeathFrames=` above zero
/// starts it at 0 (`UnitClass::ReceiveDamage`, `0x00737DB1..0x00737DBF`), and
/// `UnitClass::AI` counts it (`0x0073635B..0x0073637D`) until the count passes
/// `MaxDeathCounter=`. While it runs the Unit's vt+0x37C (`0x00746C90`)
/// answers yes and its SHP body draws death frames (`0x0073C6AD`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct UnitDeathCounter {
    value: i32,
}

impl Default for UnitDeathCounter {
    fn default() -> Self {
        Self { value: -1 }
    }
}

impl UnitDeathCounter {
    pub const fn get(self) -> i32 {
        self.value
    }

    /// Every value but the constructor's -1.
    pub const fn running(self) -> bool {
        self.value != -1
    }

    /// `0x00737DB1..0x00737DBF`: the first lethal hit starts the count, a
    /// later one leaves it. Returns whether this hit started it.
    pub fn start(&mut self) -> bool {
        if self.value != -1 {
            return false;
        }
        self.value = 0;
        true
    }

    /// `0x00736366..0x0073637D`: store the next count and answer whether the
    /// one before it had reached `max` (a signed compare).
    pub fn advance(&mut self, max: i32) -> bool {
        let old = self.value;
        self.value = old.wrapping_add(1);
        max <= old
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: i32) {
        self.value = value;
    }
}

/// Per-entity animation state component.
///
/// The entity store holds one optional clock per row. Living actors advance
/// at frame end and dying actors advance during their scheduled turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Animation {
    /// Currently playing sequence.
    sequence: SequenceKind,
    /// Current frame within the sequence (0 to frame_count - 1).
    /// Infantry draws from its private native Stage and Doing instead.
    frame_index: u16,
    /// Reached native frames accumulated since the last image advance.
    elapsed_frames: u16,
    /// True if a HoldLast sequence has reached its final frame.
    finished: bool,
}

impl Animation {
    /// Create a new Animation starting at frame 0 of the given sequence.
    pub fn new(sequence: SequenceKind) -> Self {
        Self {
            sequence,
            frame_index: 0,
            elapsed_frames: 0,
            finished: false,
        }
    }

    /// The playing sequence.
    pub fn sequence(&self) -> SequenceKind {
        self.sequence
    }

    /// The frame within the sequence.
    pub fn frame_index(&self) -> u16 {
        self.frame_index
    }

    /// Reached native frames since the last image advance.
    pub fn elapsed_frames(&self) -> u16 {
        self.elapsed_frames
    }

    /// A HoldLast sequence reached its last frame.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Switch to a different sequence, resetting frame and timing.
    /// No-op if already playing the requested sequence.
    pub fn switch_to(&mut self, sequence: SequenceKind) {
        if self.sequence != sequence {
            self.sequence = sequence;
            self.frame_index = 0;
            self.elapsed_frames = 0;
            self.finished = false;
        }
    }

    /// Install a fixture's sequence.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_sequence_for_test(&mut self, sequence: SequenceKind) {
        self.sequence = sequence;
    }

    /// Install a fixture's frame.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_frame_index_for_test(&mut self, frame_index: u16) {
        self.frame_index = frame_index;
    }

    /// Install a fixture's elapsed frames.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_elapsed_frames_for_test(&mut self, elapsed_frames: u16) {
        self.elapsed_frames = elapsed_frames;
    }

    /// Install a fixture's HoldLast end.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_finished_for_test(&mut self, finished: bool) {
        self.finished = finished;
    }
}

/// Advance the persistent Foot body counter at FootClass's post-Process
/// point for the current absolute binary frame.
///
/// `due` is `foot_body_frame_due` for this entity, this frame and this
/// state: the counter advances once when the frame is due and changes
/// nothing otherwise. The caller owns the predicate, so one frame asks it
/// once and the counter keeps its native dword wrap.
///
/// The same Foot entry is reached by Unit73647B, Infantry51BC9F and
/// Aircraft414DA3. Only the HoverAttack arm asks for a Unit; the ordinary
/// moving/idle/DeployToLand arms serve every Foot. Original concrete-class
/// controls: tools/spatial_oracle/unit_simple_deploy.json.
pub fn tick_foot_body_frame_counter(counter: &mut BodyFrameCounter, due: bool) {
    if due {
        counter.advance();
    }
}

/// `InfantryClass::DoType_Sequencer @ 0x00520AE0` (`0x00520CEB..0x00520D16`):
/// a completed action's facing hint turns the body before the next or default
/// action, through `FacingClass::UpdateFacing` (`FacingClass::snap`).
/// Takes the body facing, which the cascade borrows beside its animation.
pub fn snap_completion_facing(
    body_facing: &mut crate::sim::movement::FacingClass,
    facing: u8,
    binary_frame: u32,
) {
    body_facing.snap(u16::from(facing) << 8, binary_frame);
}

/// Advance a single animation by one reached native gameplay frame.
///
/// Returns `Some(SequenceKind)` if the sequence completed with a `TransitionTo`
/// loop mode, indicating the caller should switch to that sequence. Otherwise None.
pub fn advance_animation(
    anim: &mut Animation,
    def: &SequenceDef,
    game_options: &crate::sim::game_options::GameOptions,
) -> Option<SequenceKind> {
    let frame_delay = if def.normalized {
        game_options.normalized_anim_delay(def.frame_delay)
    } else {
        def.frame_delay
    };
    if anim.finished || frame_delay == 0 || def.frame_count == 0 {
        return None;
    }

    anim.elapsed_frames = anim.elapsed_frames.saturating_add(1);

    while anim.elapsed_frames >= frame_delay {
        anim.elapsed_frames -= frame_delay;
        anim.frame_index += 1;

        if anim.frame_index >= def.frame_count {
            match def.loop_mode {
                LoopMode::Loop => {
                    anim.frame_index = 0;
                }
                LoopMode::HoldLast => {
                    anim.frame_index = def.frame_count.saturating_sub(1);
                    anim.finished = true;
                    anim.elapsed_frames = 0;
                    return None;
                }
                LoopMode::TransitionTo(next) => {
                    anim.frame_index = 0;
                    anim.elapsed_frames = 0;
                    return Some(next);
                }
            }
        }
    }

    None
}
