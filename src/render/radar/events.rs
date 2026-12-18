//! Client-local radar-event array, animation and Spacebar history.
//!
//! Native `RadarClass` owns this beside its generated radar surfaces: one
//! array per client process, which the callers modelled so far reach only for
//! the local player. It is presentation state outside the world hash, but
//! the live records survive saved-game loads. All 17 native event types share
//! this one array (`CreateRadarEvent @ 0x0065FA70`), the one `TickRadarEvent @ 0x0065FE00`
//! lifecycle and the one eight-cell review ring. The simulation only publishes
//! `RadarEventRequest`s; admission, and the EVA lines native gates on its
//! return value, happen here. Whether a caller tests the local player first is
//! that caller's own rule: the Chronosphere's type-13 pair and trigger Action55
//! have none.
//! Type 5 is produced render-side by the radar object tracker
//! (`TechnoClass::IdleAnimDispatch 0x0070DAD7`).

use crate::util::time::{Duration, Instant};

use crate::rules::radar_event_config::RadarEventConfig;
use crate::sim::radar::RadarEventType;
use crate::sim::snapshot::saved_local_view::{SavedRadarEvent, SavedRadarEvents};
use crate::util::native_x87::{
    MaskedX87Chop53 as M, MaskedX87Ordering as Ordering, MaskedX87Value, NativeF32Bits,
    NativeF64Bits,
};

use super::geometry::native_event_initial_radius;

const CYCLE_RING_LEN: usize = 8;
const CYCLE_RESTART: Duration = Duration::from_millis(1600);

/// One row of gamemd's compiled `g_RadarEventTypeConfig @ 0x007F0998`
/// (17 rows x 16 bytes, zero writers). `[General]`'s three six-value
/// `RadarEvent*` arrays are parsed by `RulesClass` but never copied here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RadarEventTypeConfig {
    /// `+0x00`: `CreateRadarEvent` rejects a truncated integer cell distance
    /// strictly below this, against live events of the same type.
    dedup_distance_cells: i32,
    /// `+0x04`: timer2 (`event+0x30`), the frames the outline keeps drawing
    /// after the shrink phase ends (`TickRadarEvent 0x0065FE0B..0x0065FE35`).
    visible_frames: u32,
    /// `+0x08`: timer1 (`event+0x24`), the frames the event stays in the live
    /// array, still deduping, after the shrink phase ends
    /// (`CleanupExpiredEvents @ 0x006603B0`).
    lifetime_frames: u32,
    /// `+0x0C`: only unique types run the dedup scan at all.
    unique: bool,
}

const fn type_config(
    dedup_distance_cells: i32,
    visible_frames: u32,
    lifetime_frames: u32,
    unique: bool,
) -> RadarEventTypeConfig {
    RadarEventTypeConfig {
        dedup_distance_cells,
        visible_frames,
        lifetime_frames,
        unique,
    }
}

const RADAR_EVENT_TYPE_CONFIGS: [RadarEventTypeConfig; 17] = [
    type_config(8, 200, 400, true),
    type_config(8, 200, 400, false),
    type_config(8, 200, 400, false),
    type_config(8, 200, 600, true),
    type_config(8, 200, 400, true),
    type_config(6, 200, 400, true),
    type_config(2, 0, 200, true),
    type_config(8, 0, 200, true),
    type_config(2, 0, 400, true),
    type_config(5, 0, 400, false),
    type_config(8, 0, 100, false),
    type_config(8, 200, 200, true),
    type_config(8, 200, 400, false),
    type_config(8, 0, 5, false),
    type_config(8, 0, 200, true),
    type_config(8, 0, 400, true),
    type_config(8, 200, 600, true),
];

fn config_for(event_type: RadarEventType) -> RadarEventTypeConfig {
    RADAR_EVENT_TYPE_CONFIGS[event_type as usize]
}

/// Retail radar-event outline colour pairs as `(bright, dim)`, with dim being
/// the bright colour with each channel halved. Other event types leave no
/// visible outline while still occupying the event list and review ring.
fn outline_colors(event_type: RadarEventType) -> Option<([u8; 4], [u8; 4])> {
    match event_type {
        RadarEventType::Combat
        | RadarEventType::BaseUnderAttack
        | RadarEventType::HarvesterUnderAttack => {
            Some(([255, 0, 255, 255], [128, 0, 128, 255]))
        }
        RadarEventType::EnemyObjectSensed => Some(([0, 255, 255, 255], [0, 128, 128, 255])),
        RadarEventType::Noncombat
        | RadarEventType::Dropzone
        | RadarEventType::BeaconPlaced
        | RadarEventType::ConstructionComplete => Some(([255, 255, 0, 255], [128, 128, 0, 255])),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RadarEventSource {
    pub cell: (u16, u16),
    pub radar_pixel: (i32, i32),
}

#[derive(Debug, Clone)]
pub(super) struct ClientRadarEvent {
    event_type: RadarEventType,
    source: RadarEventSource,
    created_frame: u64,
    radius: f32,
    rotation: f32,
    rotation_speed: f32,
    fade: f32,
    fade_speed: f32,
    expanding: bool,
    needs_draw: bool,
    phase_started_frame: Option<u64>,
}

impl ClientRadarEvent {
    fn new(
        event_type: RadarEventType,
        source: RadarEventSource,
        current_frame: u64,
        surface_size: (i32, i32),
        config: &RadarEventConfig,
    ) -> Self {
        let initial_radius = native_event_initial_radius(source.radar_pixel, surface_size);
        Self {
            event_type,
            source,
            created_frame: current_frame,
            radius: initial_radius as f32,
            rotation: f32::from_bits(0x3f49_0fdb),
            rotation_speed: config.rotation_speed,
            fade: 0.0,
            fade_speed: config.color_speed,
            expanding: true,
            needs_draw: true,
            phase_started_frame: None,
        }
    }

    /// `TickRadarEvent @ 0x0065FE00`. Its doubles come from `[General]`
    /// (`RadarEventSpeed=`, `RadarEventRotationSpeed=`, `RadarEventColorSpeed=`),
    /// which a rules file or map can set to an infinity or to a value whose
    /// sums overflow binary32, so the arithmetic is the masked x87 and each
    /// compare follows the flag test it is read with.
    fn tick(&mut self, current_frame: u64, config: &RadarEventConfig) {
        if !self.needs_draw {
            return;
        }
        if !self.expanding
            && self.phase_started_frame.is_some_and(|started| {
                current_frame.wrapping_sub(started)
                    >= u64::from(config_for(self.event_type).visible_frames)
            })
        {
            self.needs_draw = false;
        }

        let radius = M::sub(
            load_f32(self.radius),
            M::load_f32(config.native_scalars.speed),
        );
        let min_radius_x87 = M::load_i32(config.min_radius);
        // 0x0065FE5B TEST AH,0x41: the shrunk radius stays only when Greater.
        self.radius = store_f32(if M::compare(radius, min_radius_x87) == Ordering::Greater {
            radius
        } else {
            min_radius_x87
        });
        let snap_offset = native_rotation_remainder(self.rotation);
        if self.expanding {
            let radius_difference = M::sub(load_f32(self.radius), min_radius_x87);
            let epsilon = M::load_f64(NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b));
            let absolute_difference =
                if M::compare(radius_difference, M::load_i32(0)) == Ordering::Less {
                    M::neg(radius_difference)
                } else {
                    radius_difference
                };
            // 0x0065FEB4 TEST AH,0x1: only Less or Unordered reaches the snap.
            if !less_or_unordered(M::compare(absolute_difference, epsilon)) {
                self.rotation = native_add_stored_f32(self.rotation, self.rotation_speed);
            } else if less_or_unordered(M::compare(
                load_f32(snap_offset),
                load_f32(self.rotation_speed),
            )) {
                // 0x0065FEC8 TEST AH,0x1.
                self.rotation = native_add_stored_f32(self.rotation, snap_offset);
                self.expanding = false;
                self.phase_started_frame = Some(current_frame);
            } else {
                self.rotation = native_add_stored_f32(self.rotation, self.rotation_speed);
                self.rotation_speed = native_decelerated_rotation_speed(
                    self.rotation_speed,
                    config.native_scalars.rotation_speed,
                );
            }
        }
        let tau = M::load_f64(NativeF64Bits::from_bits(0x4019_21fb_5444_2d18));
        let rotation = load_f32(self.rotation);
        // 0x0065FF75 TEST AH,0x41: a turn comes off only when Greater.
        if M::compare(rotation, tau) == Ordering::Greater {
            self.rotation = store_f32(M::sub(rotation, tau));
        }
        self.tick_fade();
    }

    /// `0x0065FF86..0x0065FFE7`: a fade below 0 (or unordered) bounces only
    /// while its speed is below 0 (or unordered); one above 1 bounces only
    /// while its speed is above 0.
    ///
    /// RESIDUAL: native compares the register sum before it stores it; this
    /// compares the stored f32, as it always did. A fade that rounds to
    /// exactly 0 or 1 on the store bounces one tick later. Not visible.
    fn tick_fade(&mut self) {
        self.fade = native_add_stored_f32(self.fade, self.fade_speed);
        let compare = |value: f32, with: f32| M::compare(load_f32(value), load_f32(with));
        if less_or_unordered(compare(self.fade, 0.0))
            && less_or_unordered(compare(self.fade_speed, 0.0))
        {
            self.fade_speed = -self.fade_speed;
            self.fade = 0.0;
        } else if compare(self.fade, 1.0) == Ordering::Greater
            && compare(self.fade_speed, 0.0) == Ordering::Greater
        {
            self.fade_speed = -self.fade_speed;
            self.fade = 1.0;
        }
    }

    fn expired(&self, current_frame: u64) -> bool {
        !self.expanding
            && self.phase_started_frame.is_some_and(|started| {
                current_frame.wrapping_sub(started)
                    >= u64::from(config_for(self.event_type).lifetime_frames)
            })
    }

    fn corners(&self) -> [(i32, i32); 4] {
        let x = (self.radius * self.rotation.cos()) as i32;
        let y = (self.radius * self.rotation.sin()) as i32;
        let (cx, cy) = self.source.radar_pixel;
        [
            (cx.wrapping_add(x), cy.wrapping_add(y)),
            (cx.wrapping_sub(y), cy.wrapping_add(x)),
            (cx.wrapping_sub(x), cy.wrapping_sub(y)),
            (cx.wrapping_add(y), cy.wrapping_sub(x)),
        ]
    }
}

/// `TEST AH,0x1` after an FCOM: C0 is set for Less and for Unordered.
fn less_or_unordered(ordering: Ordering) -> bool {
    matches!(ordering, Ordering::Less | Ordering::Unordered)
}

fn load_f32(value: f32) -> MaskedX87Value {
    M::load_f32(NativeF32Bits::from_bits(value.to_bits()))
}

/// FST/FSTP float with exceptions masked: an overflow stores the largest
/// finite binary32 under chop, an infinity or NaN stores itself.
fn store_f32(value: MaskedX87Value) -> f32 {
    f32::from_bits(M::store_f32_masked_chop(value).bits())
}

fn native_add_stored_f32(lhs: f32, rhs: f32) -> f32 {
    store_f32(M::add(load_f32(lhs), load_f32(rhs)))
}

fn native_rotation_remainder(rotation: f32) -> f32 {
    // `TickRadarEvent @ 0x0065FE69..0x0065FE98`: x87 computes
    // `(angle + pi/4) - trunc((angle + pi/4) * 2/pi) * pi/2` (the truncation
    // through `0x007C5F00`, which keeps the low dword of its qword), then
    // stores the remainder to f32 before comparing it with the f32 rotation
    // speed.
    let quarter_turn = M::load_f64(NativeF64Bits::from_bits(0x3fe9_21fb_5444_2d18));
    let two_over_pi = M::load_f64(NativeF64Bits::from_bits(0x3fe4_5f30_6dc9_c883));
    let half_turn = M::load_f64(NativeF64Bits::from_bits(0x3ff9_21fb_5444_2d18));
    let shifted = M::add(load_f32(rotation), quarter_turn);
    let turns = M::ftol_i32_low_masked(M::mul(shifted, two_over_pi));
    store_f32(M::sub(shifted, M::mul(M::load_i32(turns), half_turn)))
}

fn native_decelerated_rotation_speed(current: f32, base: NativeF32Bits) -> f32 {
    // `0x0065FF23..0x0065FF58` keeps the floor extended for the compare but
    // rounds the subtraction to the native f32 local before selecting;
    // TEST AH,0x41 keeps the floor only when it is Greater.
    let base = M::load_f32(base);
    let floor = M::mul(base, load_f32(f32::from_bits(0x3eaa_aaab)));
    let step = M::mul(base, load_f32(f32::from_bits(0x3ca3_d70a)));
    let decelerated = load_f32(store_f32(M::sub(load_f32(current), step)));
    store_f32(if M::compare(floor, decelerated) == Ordering::Greater {
        floor
    } else {
        decelerated
    })
}

/// The live event array plus the independent eight-cell review ring from
/// `InitRadarEvent @ 0x0065FB80`. The live array is intentionally uncapped.
#[derive(Debug)]
pub struct ClientRadarEvents {
    events: Vec<ClientRadarEvent>,
    /// Erase visits since the last picture, including events with no draw colour.
    erased_outlines: Vec<[(i32, i32); 4]>,
    cycle_cells: [Option<(u16, u16)>; CYCLE_RING_LEN],
    newest_ring_index: Option<usize>,
    cycle_index: Option<usize>,
    last_cycle_at: Option<Instant>,
    last_advanced_frame: Option<u64>,
    suppress_until_baseline: bool,
}

impl Default for ClientRadarEvents {
    fn default() -> Self {
        Self {
            events: Vec::new(),
            erased_outlines: Vec::new(),
            cycle_cells: [None; CYCLE_RING_LEN],
            newest_ring_index: None,
            cycle_index: None,
            last_cycle_at: None,
            last_advanced_frame: None,
            suppress_until_baseline: true,
        }
    }
}

impl ClientRadarEvents {
    pub fn reset_for_view_change(&mut self) {
        *self = Self::default();
    }

    /// RadarInit655B20 rebuilds the object tracker without deleting live
    /// RadarEvents. A baseline scan must not manufacture new sightings.
    pub fn restart_tracker_baseline(&mut self) {
        self.suppress_until_baseline = true;
        self.erased_outlines.clear();
    }

    /// Save6607D0 copies the live array in insertion order. Keep animation
    /// and dedup state, including events which have stopped drawing.
    pub fn saved(&self) -> SavedRadarEvents {
        SavedRadarEvents {
            last_advanced_frame: self.last_advanced_frame,
            events: self
                .events
                .iter()
                .map(|event| SavedRadarEvent {
                    event_type: event.event_type,
                    cell: event.source.cell,
                    radar_pixel: event.source.radar_pixel,
                    created_frame: event.created_frame,
                    radius: event.radius.to_bits(),
                    rotation: event.rotation.to_bits(),
                    rotation_speed: event.rotation_speed.to_bits(),
                    fade: event.fade.to_bits(),
                    fade_speed: event.fade_speed.to_bits(),
                    expanding: event.expanding,
                    needs_draw: event.needs_draw,
                    phase_started_frame: event.phase_started_frame,
                })
                .collect(),
        }
    }

    /// Load660840 replaces the outgoing array without calling CreateRadarEvent
    /// or advancing it. PostLoad660C50 clears only the review ring. Validate
    /// before publication so a rejected save leaves the outgoing owner intact.
    pub fn from_saved(saved: SavedRadarEvents) -> Result<Self, SavedRadarEventsError> {
        let events = saved
            .events
            .into_iter()
            .enumerate()
            .map(|(index, event)| {
                let [radius, rotation, rotation_speed, fade, fade_speed] = [
                    event.radius,
                    event.rotation,
                    event.rotation_speed,
                    event.fade,
                    event.fade_speed,
                ]
                .map(f32::from_bits);
                if ![radius, rotation, rotation_speed, fade, fade_speed]
                    .into_iter()
                    .all(f32::is_finite)
                {
                    return Err(SavedRadarEventsError::NonFiniteAnimation { index });
                }
                Ok(ClientRadarEvent {
                    event_type: event.event_type,
                    source: RadarEventSource {
                        cell: event.cell,
                        radar_pixel: event.radar_pixel,
                    },
                    created_frame: event.created_frame,
                    radius,
                    rotation,
                    rotation_speed,
                    fade,
                    fade_speed,
                    expanding: event.expanding,
                    needs_draw: event.needs_draw,
                    phase_started_frame: event.phase_started_frame,
                })
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            events,
            last_advanced_frame: saved.last_advanced_frame,
            ..Self::default()
        })
    }

    pub fn finish_baseline(&mut self) {
        self.suppress_until_baseline = false;
    }

    /// The tracker's type-5 feed. The first object scan after a load or view
    /// change is a baseline, not a sighting, so it creates nothing.
    pub(super) fn create_enemy_sensed(
        &mut self,
        source: RadarEventSource,
        current_frame: u64,
        surface_size: (i32, i32),
        config: &RadarEventConfig,
    ) -> bool {
        if self.suppress_until_baseline {
            return false;
        }
        self.create(
            RadarEventType::EnemyObjectSensed,
            source,
            current_frame,
            surface_size,
            config,
        )
    }

    /// `CreateRadarEvent @ 0x0065FA70`: a unique type scans the entire live
    /// array for events of its own type and is suppressed only when the
    /// truncated integer Euclidean cell distance is below the type's dedup
    /// distance. Equality is accepted, and an event that stopped drawing still
    /// dedupes until cleanup removes it. Only accepted events enter the
    /// eight-cell review ring (`0x0065FC6E..0x0065FC99`). Native callers gate
    /// their EVA line on this return value.
    pub(super) fn create(
        &mut self,
        event_type: RadarEventType,
        source: RadarEventSource,
        current_frame: u64,
        surface_size: (i32, i32),
        config: &RadarEventConfig,
    ) -> bool {
        let type_config = config_for(event_type);
        let duplicate = type_config.unique
            && self.events.iter().any(|event| {
                if event.event_type != event_type {
                    return false;
                }
                let dx = i32::from(event.source.cell.0).wrapping_sub(i32::from(source.cell.0));
                let dy = i32::from(event.source.cell.1).wrapping_sub(i32::from(source.cell.1));
                dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))
                    < type_config.dedup_distance_cells * type_config.dedup_distance_cells
            });
        if duplicate {
            return false;
        }

        self.events.push(ClientRadarEvent::new(
            event_type,
            source,
            current_frame,
            surface_size,
            config,
        ));
        self.remember_event_cell((source.cell.0 as i16, source.cell.1 as i16));
        true
    }

    /// RecentEventCellRing::Push660B80 stores the supplied CellStruct in
    /// the same review ring as InitRadarEvent65FC6E..65FC99. Reinforcement
    /// arrival65DB97 reaches this leaf directly, without creating an outline
    /// or an EVA request. Packed cell halves are copied without clamping.
    /// The slot labels are private; the existing ring retains insertion and
    /// Spacebar review order, including overwriting the oldest of eight cells.
    pub(super) fn remember_event_cell(&mut self, cell: (i16, i16)) {
        let index = self
            .newest_ring_index
            .map_or(0, |index| (index + 1) % CYCLE_RING_LEN);
        self.cycle_cells[index] = Some((cell.0 as u16, cell.1 as u16));
        self.newest_ring_index = Some(index);
        self.cycle_index = Some(index);
    }

    /// Admit a simulation-published request at `current_frame`.
    ///
    /// Events normally age when a radar frame is composed. Catching up to the
    /// previous frame first keeps an already-expired event from deduping this
    /// one when no radar frame was composed in between; the new event still
    /// takes its first tick in its own creation frame. `geometry` is the
    /// event's radar pixel and the generated surface size; without a surface
    /// (no resolved playfield) the event starts at its minimum radius.
    pub fn admit(
        &mut self,
        request: crate::sim::radar::RadarEventRequest,
        current_frame: u64,
        geometry: Option<((i32, i32), (i32, i32))>,
        config: &RadarEventConfig,
    ) -> bool {
        if let Some(previous_frame) = current_frame.checked_sub(1) {
            self.advance_to_frame(previous_frame, config);
        }
        let (radar_pixel, surface_size) = geometry.unwrap_or(((0, 0), (0, 0)));
        self.create(
            request.event_type,
            RadarEventSource {
                cell: (request.rx, request.ry),
                radar_pixel,
            },
            current_frame,
            surface_size,
            config,
        )
    }

    /// `RadarClass::Draw @ 0x0065336D` ticks before `RadarClass::Update` draws.
    /// A newly created event therefore receives its first state step in its
    /// creation frame. Missed presentation frames are caught up in native
    /// frame order; an event never ticks before its own creation frame.
    pub fn advance_to_frame(&mut self, current_frame: u64, config: &RadarEventConfig) {
        // Native 65FDD0 visits each live event once per radar AI call. A
        // synchronous Action55 admission can follow the already-rendered
        // frame, including after Load660840. Its catch-up must not rewind
        // this marker and replay that frame on the next draw.
        if self
            .last_advanced_frame
            .is_some_and(|frame| current_frame <= frame)
        {
            return;
        }
        let first = self
            .last_advanced_frame
            .map_or(current_frame, |frame| frame.wrapping_add(1));
        if first <= current_frame {
            for frame in first..=current_frame {
                for event in &mut self.events {
                    if event.created_frame <= frame {
                        // 65FE3B erases before changing radius or rotation, including
                        // the final tick which clears needs_draw.
                        if event.needs_draw {
                            self.erased_outlines.push(event.corners());
                        }
                        event.tick(frame, config);
                    }
                }
                self.events.retain(|event| !event.expired(frame));
            }
        }
        self.last_advanced_frame = Some(current_frame);
    }

    pub(super) fn take_erased_outlines(&mut self) -> Vec<[(i32, i32); 4]> {
        std::mem::take(&mut self.erased_outlines)
    }

    /// The outlines' pixels on a `canvas`-sized surface, in draw order:
    /// `put` stores one.
    pub fn draw(
        &self,
        canvas: (u32, u32),
        surface_size: (i32, i32),
        destination_offset: (i32, i32),
        mut put: impl FnMut((u32, u32), [u8; 4]),
    ) {
        // `TickAndDrawRadarEvents @ 0x00660000` walks ascending insertion order.
        let clip_width = surface_size.0.max(0) as u32;
        let clip_height = surface_size.1.max(0) as u32;
        for event in self.events.iter().filter(|event| event.needs_draw) {
            let Some((bright, dim)) = outline_colors(event.event_type) else {
                continue;
            };
            let corners = event.corners();
            let dx = (corners[0].0 - corners[1].0).abs();
            let dy = (corners[0].1 - corners[1].1).abs();
            let max_dist = dx.max(dy);
            let mut gradient_step = if max_dist > 0 {
                (event.radius * 2.0) * std::f32::consts::FRAC_1_SQRT_2 / max_dist as f32
                    * event.fade_speed
            } else {
                0.0
            };
            let mut gradient_pos = event.fade;
            for edge in 0..4 {
                draw_ping_pong_gradient_line(
                    canvas,
                    destination_offset.0,
                    destination_offset.1,
                    clip_width,
                    clip_height,
                    (
                        corners[edge].0.wrapping_add(destination_offset.0),
                        corners[edge].1.wrapping_add(destination_offset.1),
                    ),
                    (
                        corners[(edge + 1) % 4].0.wrapping_add(destination_offset.0),
                        corners[(edge + 1) % 4].1.wrapping_add(destination_offset.1),
                    ),
                    bright,
                    dim,
                    &mut gradient_step,
                    &mut gradient_pos,
                    &mut put,
                );
            }
        }
    }

    /// The cell of the newest live base- or harvester-under-attack event:
    /// what the browser touch HUD points to when it is off the screen.
    pub fn newest_attack_cell(&self) -> Option<(u16, u16)> {
        self.events
            .iter()
            .filter(|event| {
                matches!(
                    event.event_type,
                    RadarEventType::BaseUnderAttack | RadarEventType::HarvesterUnderAttack
                )
            })
            .max_by_key(|event| event.created_frame)
            .map(|event| event.source.cell)
    }

    pub fn cycle_cell(&mut self, now: Instant) -> Option<(u16, u16)> {
        let newest = self.newest_ring_index?;
        let restart = self
            .last_cycle_at
            .is_none_or(|last| now.saturating_duration_since(last) >= CYCLE_RESTART);
        let index = if restart {
            newest
        } else {
            let current = self.cycle_index.unwrap_or(newest);
            let previous = current.checked_sub(1).unwrap_or(CYCLE_RING_LEN - 1);
            if self.cycle_cells[previous].is_some() {
                previous
            } else {
                newest
            }
        };
        self.cycle_index = Some(index);
        self.last_cycle_at = Some(now);
        self.cycle_cells[index]
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.events.len()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SavedRadarEventsError {
    #[error("saved radar event {index} has a non-finite animation scalar")]
    NonFiniteAnimation { index: usize },
    #[error("save has no retained radar event array")]
    Missing,
}

/// A live two-alert regression fixture built through the normal admission
/// and animation owners. Native storage semantics come from Save6607D0 /
/// Load660840; these Rust values are not native animation goldens.
#[cfg(any(test, feature = "test-support"))]
pub fn saved_radar_fixture() -> SavedRadarEvents {
    let mut events = ClientRadarEvents::default();
    let config = RadarEventConfig::default();
    for (kind, cell, frame) in [
        (RadarEventType::BaseUnderAttack, (31, 45), 90),
        (RadarEventType::EnemyObjectSensed, (63, 18), 92),
    ] {
        assert!(events.admit(
            crate::sim::radar::RadarEventRequest::new(kind, cell.0, cell.1),
            frame,
            Some(((74, 35), (140, 108))),
            &config,
        ));
        events.advance_to_frame(frame, &config);
    }
    events.advance_to_frame(100, &config);
    events.saved()
}

fn blend_color(start: [u8; 4], end: [u8; 4], position: f32) -> [u8; 4] {
    let t = position.clamp(0.0, 1.0);
    [
        (start[0] as f32 + (end[0] as f32 - start[0] as f32) * t) as u8,
        (start[1] as f32 + (end[1] as f32 - start[1] as f32) * t) as u8,
        (start[2] as f32 + (end[2] as f32 - start[2] as f32) * t) as u8,
        255,
    ]
}

fn clip_line_to_rect(
    mut x0: i32,
    mut y0: i32,
    mut x1: i32,
    mut y1: i32,
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
) -> Option<((i32, i32), (i32, i32))> {
    if max_x < min_x || max_y < min_y {
        return None;
    }
    const LEFT: u8 = 1;
    const RIGHT: u8 = 2;
    const TOP: u8 = 4;
    const BOTTOM: u8 = 8;
    let outcode = |x: i32, y: i32| -> u8 {
        let mut code = 0;
        if x < min_x {
            code |= LEFT;
        } else if x > max_x {
            code |= RIGHT;
        }
        if y < min_y {
            code |= TOP;
        } else if y > max_y {
            code |= BOTTOM;
        }
        code
    };
    let mut c0 = outcode(x0, y0);
    let mut c1 = outcode(x1, y1);
    loop {
        if (c0 | c1) == 0 {
            return Some(((x0, y0), (x1, y1)));
        }
        if (c0 & c1) != 0 {
            return None;
        }
        let out = if c0 != 0 { c0 } else { c1 };
        let dx = i64::from(x1) - i64::from(x0);
        let dy = i64::from(y1) - i64::from(y0);
        let (nx, ny) = if (out & TOP) != 0 {
            let x = if dy != 0 {
                (i64::from(x0) + dx * (i64::from(min_y) - i64::from(y0)) / dy) as i32
            } else {
                x0
            };
            (x, min_y)
        } else if (out & BOTTOM) != 0 {
            let x = if dy != 0 {
                (i64::from(x0) + dx * (i64::from(max_y) - i64::from(y0)) / dy) as i32
            } else {
                x0
            };
            (x, max_y)
        } else if (out & RIGHT) != 0 {
            let y = if dx != 0 {
                (i64::from(y0) + dy * (i64::from(max_x) - i64::from(x0)) / dx) as i32
            } else {
                y0
            };
            (max_x, y)
        } else {
            let y = if dx != 0 {
                (i64::from(y0) + dy * (i64::from(min_x) - i64::from(x0)) / dx) as i32
            } else {
                y0
            };
            (min_x, y)
        };
        if out == c0 {
            x0 = nx;
            y0 = ny;
            c0 = outcode(x0, y0);
        } else {
            x1 = nx;
            y1 = ny;
            c1 = outcode(x1, y1);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ping_pong_gradient_line(
    (canvas_width, canvas_height): (u32, u32),
    clip_left: i32,
    clip_top: i32,
    clip_width: u32,
    clip_height: u32,
    start: (i32, i32),
    end: (i32, i32),
    start_color: [u8; 4],
    end_color: [u8; 4],
    gradient_step: &mut f32,
    gradient_position: &mut f32,
    put: &mut impl FnMut((u32, u32), [u8; 4]),
) {
    let min_x = clip_left.max(0);
    let min_y = clip_top.max(0);
    let max_x = clip_left
        .saturating_add(clip_width as i32)
        .min(canvas_width as i32)
        .saturating_sub(1);
    let max_y = clip_top
        .saturating_add(clip_height as i32)
        .min(canvas_height as i32)
        .saturating_sub(1);
    let Some((mut clipped_start, mut clipped_end)) =
        clip_line_to_rect(start.0, start.1, end.0, end.1, min_x, min_y, max_x, max_y)
    else {
        return;
    };
    if clipped_start.0 > clipped_end.0 {
        std::mem::swap(&mut clipped_start, &mut clipped_end);
    }
    let (mut x0, mut y0) = clipped_start;
    let (x1, y1) = clipped_end;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        put(
            (x0 as u32, y0 as u32),
            blend_color(start_color, end_color, *gradient_position),
        );
        *gradient_position += *gradient_step;
        if *gradient_position < 0.0 && *gradient_step < 0.0 {
            *gradient_position = 0.0;
            *gradient_step = -*gradient_step;
        } else if *gradient_position > 1.0 && *gradient_step > 0.0 {
            *gradient_position = 1.0;
            *gradient_step = -*gradient_step;
        }
        if x0 == x1 && y0 == y1 {
            break;
        }
        let twice = error * 2;
        if twice >= dy {
            error += dy;
            x0 += sx;
        }
        if twice <= dx {
            error += dx;
            y0 += sy;
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
#[path = "events_tests.rs"]
mod tests;
