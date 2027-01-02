//! The Foot body-animation counter and the Unit firing and death counters,
//! which `animation` advances.

use crate::rules::animation_sequence::SequenceKind;
use crate::rules::animation_sequence::{FacingSlots, LoopMode, SequenceDef};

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

    /// Cancel the firing animation and return to the resting -1 state.
    pub fn reset(&mut self) {
        self.value = -1;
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

/// Borrowed frame data from the rules owner. Infantry keeps its signed native
/// record and Doing identity; generic Unit/Building definitions retain their
/// existing presentation vocabulary. This view owns no mutable state.
pub enum ShpFrameDefinition<'a> {
    Infantry(&'a crate::rules::infantry_sequence::InfantrySequenceEntry),
    Generic(&'a SequenceDef),
}

impl<'a> From<&'a crate::rules::infantry_sequence::InfantrySequenceEntry>
    for ShpFrameDefinition<'a>
{
    fn from(value: &'a crate::rules::infantry_sequence::InfantrySequenceEntry) -> Self {
        Self::Infantry(value)
    }
}

impl<'a> From<&'a SequenceDef> for ShpFrameDefinition<'a> {
    fn from(value: &'a SequenceDef) -> Self {
        Self::Generic(value)
    }
}

/// Select a signed SHP frame. Native Infantry518D80, arithmetic518E08..1F
/// and518F3B..88: clamp the signed count to1, divide full Stage, then add
/// the positive facing stride and start with DWORD wrapping. Native keeps
/// EAX signed through DrawIt5195DA; asset consumers check the frame boundary.
///
/// The caller owns selected type, Doing and body/Jumpjet target facing. Native
/// evidence: tools/spatial_oracle/anytown_damage/foot_missions.json,
/// draw_stage_modulo_receipt and infantry_frame_selection_receipt.
pub fn resolve_shp_frame<'a>(
    def: impl Into<ShpFrameDefinition<'a>>,
    facing: u8,
    frame_index: i32,
) -> i32 {
    match def.into() {
        ShpFrameDefinition::Infantry(record) => resolve_shp_frame_parts(
            record.start_frame,
            record.frames_per_facing,
            record.facings,
            i32::from(infantry_facing_slot(facing)),
            frame_index,
        ),
        ShpFrameDefinition::Generic(def) => resolve_generic_shp_frame(def, facing, frame_index),
    }
}

/// Facing byte to infantry frame-block slot (0..=7), counter-clockwise from
/// screen-north. Exposed for render-side fallbacks that have to pick a standing
/// pose without a `SequenceDef` in hand.
pub fn infantry_facing_slot(facing: u8) -> u16 {
    INFANTRY_FACING_SLOT_TABLE[infantry_facing_step32(facing)] as u16
}

pub fn resolve_shp_frame_parts(
    start: i32,
    count: i32,
    stride: i32,
    slot: i32,
    frame_index: i32,
) -> i32 {
    let within = frame_index % count.max(1);
    let direction = if stride > 0 {
        slot.wrapping_mul(stride)
    } else {
        0
    };
    start.wrapping_add(direction).wrapping_add(within)
}

/// Facing-to-frame-slot table for infantry bodies, transcribed from the
/// original engine's 32-dword table.
///
/// Indexed by [`infantry_facing_step32`]. The two trailing 7s are what make the
/// north arc wrap early: slot boundaries land 4/256 of a turn *before* the
/// octant centers rather than on them, so the arc for slot 7 is facing bytes
/// 236..=255 plus 0..=11, not the symmetric 240..=15. That bias is native
/// behavior, not an artifact of the transcription.
pub const INFANTRY_FACING_SLOT_TABLE: [u8; 32] = [
    7, 7, 6, 6, 6, 6, 5, 5, 5, 5, 4, 4, 4, 4, 3, 3, 3, 3, 2, 2, 2, 2, 1, 1, 1, 1, 0, 0, 0, 0, 7, 7,
];

/// Quantize a facing byte to the 32-step index into [`INFANTRY_FACING_SLOT_TABLE`].
///
/// The original computes this from the 16-bit facing as
/// `((facing16 >> 10) + 1) >> 1 & 0x1F`. Only bits 10..=15 of the 16-bit facing
/// survive that shift, and those are exactly bits 2..=7 of the facing byte, so
/// the byte carries every bit the native expression can see — matching it needs
/// no 16-bit plumbing. The `+ 1` before the final shift is a round-half-up, which
/// is why this is not the same as truncating the facing into eight buckets.
pub fn infantry_facing_step32(facing: u8) -> usize {
    usize::from(crate::util::direction_tables::step32_from_facing16(
        u16::from(facing) << 8,
    ))
}

pub fn resolve_generic_shp_frame(def: &SequenceDef, facing: u8, frame_index: i32) -> i32 {
    let slot = match def.facing_slots {
        FacingSlots::InfantryTable => infantry_facing_slot(facing),
        FacingSlots::VehicleOctant if def.facings == VEHICLE_FACING_SLOTS => {
            vehicle_facing_slot(facing)
        }
        FacingSlots::VehicleOctant => 0,
    };
    resolve_shp_frame_parts(
        i32::from(def.start_frame),
        i32::from(def.frame_count),
        if def.facings <= 1 {
            0
        } else {
            i32::from(def.facing_multiplier)
        },
        i32::from(slot),
        frame_index,
    )
}

/// Number of frame blocks an SHP vehicle body must declare for its facing
/// slots to be used at all. Any other count draws slot 0 for every facing.
pub const VEHICLE_FACING_SLOTS: u8 = 8;

/// Facing byte to SHP vehicle frame-block slot.
///
/// The original computes `(((facing16 >> 12) + 1) >> 1) + 1 & 7`. As above, the
/// shift keeps only bits 12..=15 of the 16-bit facing, which are bits 4..=7 of
/// the byte. The inner `+ 1` rounds to the nearest octant; the outer `+ 1` is
/// what puts NW — not N — at frame 0 of every block.
pub fn vehicle_facing_slot(facing: u8) -> u16 {
    u16::from((crate::util::direction::direction_from_facing(facing) + 1) & 7)
}
