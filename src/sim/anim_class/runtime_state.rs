//! Pure animation instance draw/runtime/display/remap state types shared
//! across `components` and `anim_class`.

use crate::rules::house_colors::HouseColorIndex;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use serde::{Deserialize, Serialize};

pub const COMBAT_EXPLOSION_DRAW_FLAGS: u32 = 0x2600;
pub const COMBAT_EXPLOSION_Z_ADJUST: i32 = -15;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimRuntime {
    pub current_frame: i32,
    pub frame_step: i32,
    pub delay_remaining: i32,
    pub rate_reload: u16,
    pub frame_timer: CdTimer,
    pub loop_remaining: u8,
    pub first_ai_guard: bool,
    pub constructor_reverse: bool,
    pub inactive: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub is_veins: bool,
    #[serde(default)]
    pub temporal_paused: bool,
}

/// Per-instance animation draw bytes independent of the art type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimDrawRuntime {
    pub hidden: bool,
    pub special_hidden: bool,
    pub translucency_ramp: u8,
    pub forced_translucent: bool,
    /// Kratos `Anim.X.TranslucentInCloak=`: force the 50/75% blitter while
    /// the attached host is cloaked, without disturbing the temporal-erase
    /// `forced_translucent` flag.
    #[serde(default)]
    pub kratos_translucent: bool,
}

/// Retained animation display inputs independent of display-layer membership.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimDisplayState {
    pub marked_on_map: bool,
    pub y_sort_adjust: i32,
}

impl AnimDisplayState {
    pub fn y_sort_adjust(&self) -> i32 {
        self.y_sort_adjust
    }
}

/// Producer-selected palette conversion frozen at animation creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AnimRemap {
    ColorScheme(HouseColorIndex),
    House(InternedId),
    ExtraBuildingScheme {
        house: InternedId,
        palette: InternedId,
    },
}

/// The draw flags of a damage fire and other trailer animations.
pub const TRAILER_DRAW_FLAGS: u32 = 0x600;
/// The damage fire slots a Techno carries.
pub const DAMAGE_FIRE_SLOT_COUNT: usize = 8;
