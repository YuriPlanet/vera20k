//! Optional skirmish radar. The same terrain field drives detection, the
//! battlefield and the minimap. A contact is only an estimate. Sight identifies
//! it until both eyes and radar lose it. Orders go to the reported cell.
//!
//! The local receiver simulation runs only in skirmish. A satellite pass
//! comes directly from the match fog view, independent of those receivers.

pub(super) mod controls;
mod ground;
pub(super) mod steering;
mod sweep;

use std::collections::BTreeMap;

use crate::app::input::entity_pick::HoverObject;
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::app::presentation::render::GameRenderCtx;
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::render::batch::CameraUniform;
use crate::render::draw_state::DrawState;
use crate::render::radar::visibility::radar_fresh_mode_one_membership;
use crate::render::radar_coverage::{
    AirBeam, ContactIcon, ContactInstance, CoverageMoment, CoverageView, MAX_AIR_TRACKS,
    SelectedRadar, world_point,
};
use crate::render::snapshot::SnapshotObject;
use crate::rules::house_colors::HouseColorIndex;
use crate::rules::object_type::{Ability, ObjectType};
use crate::rules::phobos_shields::AffectedHouse;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy::has_weapon_ability;
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::Simulation;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

use ground::{Cover, Emitter, Relief};
use steering::{AirReport, Mode, Sector, Situation, Tracker};
use sweep::{Reading, Receiver, Sweep};

/// Frames a contact drifts toward one place before it picks the next.
const DRIFT_FRAMES: u32 = 180;
/// The furthest a contact shows from the enemy it stands for, in leptons.
const DRIFT_REACH: f32 = 384.0;
/// Frames after losing sight of an enemy until its contact drifts fully.
const DRIFT_ONSET: f32 = 60.0;
/// Seconds a contact trails the place it is on its way to, so that it glides
/// at any game speed.
const FOLLOW_SECONDS: f32 = 0.12;
/// Seconds a contact takes to go once the enemy is in sight or lost.
const SIGHTED_SECONDS: f32 = 0.35;
const LOST_SECONDS: f32 = 0.6;
/// A contact icon's radius at the original zoom, in interface pixels, and how
/// much further off the pointer still picks it.
const ICON_RADIUS: f32 = 12.0;
const ICON_GRAB: f32 = 4.0;

/// Brief opacity changes only. Coverage and orders take effect immediately.
const FADE_SECONDS: f32 = 0.22;
const FOCUS_SECONDS: f32 = 0.14;
/// Atmospheric rings have their own period, independent of intelligence updates.
const PULSE_SECONDS: f64 = 2.5;
/// Keep the array's slow currents in phase across 192 waves (a multiple of 2, 3 and 4).
const ARRAY_PULSE_CYCLES: f64 = 96.;
/// An antenna clearing a crest can light the entire next terrace at once.
/// Only the projected terrain brightness eases between those two views.
const CREST_SECONDS: f32 = 0.20;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Provider {
    emitter: Emitter,
    mobile: bool,
    sector: Option<Sector>,
    /// Only the ground projection can be between two scan bearings.
    drawn_bearing: Option<u16>,
}

impl Provider {
    fn reach(self) -> f32 {
        self.sector
            .map_or(ground::REACH, |s| ground::arc_reach(s.degrees))
    }

    // Cache terrain out to the narrowest arc once per vehicle cell.
    // Changing width or bearing then only clips this field.
    fn terrain(self, relief: &Relief) -> std::sync::Arc<Cover> {
        let reach = if self.sector.is_some() {
            ground::MAX_REACH
        } else {
            ground::REACH
        };
        std::sync::Arc::new(Cover::terrain(relief, self.origin(), reach))
    }

    fn origin(self) -> Emitter {
        if self.mobile {
            Emitter {
                center: self.emitter.center.map(|at| at.floor() + 0.5),
            }
        } else {
            self.emitter
        }
    }
}

#[derive(Clone)]
struct Radar {
    source: Provider,
    cover: Cover,
    /// Only moving units need the terrain field without a range limit.
    terrain: Option<std::sync::Arc<Cover>>,
    /// Unclipped terrain at the preceding antenna position, before applying
    /// the current angle and range. Never used to admit contacts.
    previous_terrain: Option<(f64, std::sync::Arc<Cover>)>,
}

impl Radar {
    fn new(relief: &Relief, source: Provider) -> Self {
        let terrain = source.mobile.then(|| source.terrain(relief));
        let cover = match &terrain {
            None => Cover::of(relief, source.emitter),
            Some(shadows) => {
                let mut cover = shadows.as_ref().clone();
                cover.limit_range(source.emitter, source.sector, source.drawn_bearing);
                cover
            }
        };
        Self {
            source,
            cover,
            terrain,
            previous_terrain: None,
        }
    }

    /// While crossing a cell, interpolate only the projected brightness.
    /// Apply the current aperture afterwards so tracking and steering stay exact.
    fn relocate(
        &mut self,
        relief: &Relief,
        source: Provider,
        ground_changed: bool,
        clock: Option<f64>,
    ) {
        if ground_changed
            || !source.mobile
            || self.terrain.is_none()
            || self.source.sector.is_some() != source.sector.is_some()
        {
            *self = Self::new(relief, source);
            return;
        }
        if self.source.origin() != source.origin() {
            let previous = self.terrain.replace(source.terrain(relief));
            // A teleport and a change of owner must not leave an afterimage.
            self.previous_terrain = if source.sector.is_some()
                && source.emitter.distance(self.source.emitter.center) < 1.5
            {
                clock.zip(previous)
            } else {
                None
            };
        }
        let Some(terrain) = self.terrain.as_ref() else {
            return;
        };
        self.cover.clone_from(terrain);
        if let Some((began, previous)) = &self.previous_terrain {
            let phase = clock.map_or(1., |now| smooth((now - began) as f32 / CREST_SECONDS));
            if phase < 1. {
                self.cover.fade_ground_from(previous, phase);
            } else {
                self.previous_terrain = None;
            }
        }
        self.cover
            .limit_range(source.emitter, source.sector, source.drawn_bearing);
        self.source = source;
    }
}

/// The union of all working stations. The previous field exists only for
/// crossfading the picture. Never consult it for detection.
#[derive(Default)]
struct Network {
    was: Cover,
    is: Cover,
    changed: Option<f64>,
}

impl Network {
    fn way(&self, now: f64) -> f32 {
        self.changed
            .map_or(1.0, |at| smooth((now - at) as f32 / FADE_SECONDS))
    }

    fn replace(&mut self, cover: Cover, now: f64) {
        self.was = std::mem::replace(&mut self.is, cover);
        self.changed = Some(now);
    }
}

struct Focus {
    /// Placement previews have no installed receiver.
    selected_id: Option<u64>,
    radar: Radar,
    strength: f32,
    idle: f32,
    leaving: bool,
}

/// A reported position and the flight state observed at the same time.
#[derive(Clone, Copy)]
struct Fix {
    at: [f32; 3],
    airborne: bool,
}

/// Only enemies actually seen by the player need an identification record.
struct Sighting {
    /// Only direct vision supplies a silhouette. Never consult an unseen
    /// unit's current disguise, heading, turret, animation or health.
    shape: RadarShape,
    icon: ContactIcon,
    sample: [f32; 2],
    sample_frame: u32,
    course: u16,
    turn_frame: u32,
    /// Consumed once on the transition from direct sight to fog.
    direct: Option<Fix>,
    /// Last simulation frame in direct sight. Drives the onset of drift.
    frame: u32,
    /// Last presentation update in direct sight or radar coverage.
    observed: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct RadarShape {
    pub kind: InternedId,
    pub category: EntityCategory,
    pub voxel: bool,
    pub color: HouseColorIndex,
    pub heading: u16,
}

impl Sighting {
    fn follow_mark(&mut self, at: [f32; 3], frame: u32) {
        let elapsed = frame.wrapping_sub(self.sample_frame);
        if elapsed >= 8 {
            let [x, y, _] = at;
            let dx = (x - self.sample[0]) * 256.;
            let dy = (y - self.sample[1]) * 256.;
            // Ignore motion that can be explained by the radar's own drift.
            if dx.hypot(dy) > 8. * elapsed as f32 {
                self.course = crate::util::direction_tables::facing16_from_delta(
                    dx.round() as i32,
                    dy.round() as i32,
                );
            }
            self.sample = [x, y];
            self.sample_frame = frame;
        }
        self.turn_toward_course(frame);
    }

    fn turn_toward_course(&mut self, frame: u32) {
        // At most one of the 32 voxel facings per game frame. A redraw
        // during pause cannot turn a silhouette or advance the radar.
        let limit = 2048 * frame.wrapping_sub(self.turn_frame).min(16) as i32;
        let delta = i32::from(self.course.wrapping_sub(self.shape.heading) as i16);
        self.shape.heading = self
            .shape
            .heading
            .wrapping_add_signed(delta.clamp(-limit, limit) as i16);
        self.turn_frame = frame;
    }
}

/// The mark of an enemy out of sight.
#[derive(Clone, Copy, Debug)]
struct Contact {
    /// Where it shows, in cells and leptons of height.
    at: [f32; 3],
    /// Whether the last reading could guide an aerial track.
    airborne: bool,
    /// Its owner's colour, linear.
    color: [f32; 3],
    icon: ContactIcon,
    /// Time of acquisition, in seconds.
    came: f64,
    /// The last time a directional sweep updated this mark.
    echo: Option<f64>,
    /// The second it began to go at, and those it takes.
    goes: Option<(f64, f32)>,
    /// How far the pointer has lit it up, 0..1.
    hover: f32,
    /// The update that last had it reported.
    reported: u64,
}

/// Frames go from horizontal to the array's mechanical stop, inclusive.
pub(crate) fn elevation_frame(angle: u8, frames: u32) -> u32 {
    let span = u64::from(steering::MAX_TILT);
    let position = u64::from(angle.min(steering::MAX_TILT)) * u64::from(frames.saturating_sub(1));
    ((position + span / 2) / span) as u32
}

/// The radar coverage of the match on screen.
#[derive(Default)]
pub struct RadarCoverage {
    relief: Relief,
    /// The terrain writes the relief was read after.
    relief_writes: Option<(u64, u64)>,
    relief_frame: u32,
    /// Seconds the match has been on screen, and the clock it was last at. It
    /// stands while the game does.
    now: f64,
    clock_ms: Option<u64>,
    updates: u64,
    frame: u32,
    /// The player whose view this is.
    viewer: Option<InternedId>,
    radars: BTreeMap<u64, Radar>,
    pub(super) arrays: BTreeMap<u64, Tracker>,
    pub(super) controls: controls::Controls,
    focus: Option<Focus>,
    all: Network,
    // Placement changes the small focus texture only. A large allied
    // network can stay resident for the lifetime of its stations.
    ground_revision: u64,
    network_revision: u64,
    focus_revision: u64,
    sightings: BTreeMap<u64, Sighting>,
    contacts: BTreeMap<u64, Contact>,
    sweep: Sweep,
    satellite: Option<[f32; 6]>,
    /// The last picture's airborne sightings. Anonymous returns retain the
    /// same measurement error as the marker seen by the player.
    air: Vec<AirReport>,
    air_beams: [Option<AirBeam>; MAX_AIR_TRACKS],
    /// Changes with every picture that differs from the last.
    picture: u64,
    moved: bool,
}

/// What one update reads.
struct Inputs<'a> {
    frame: &'a PresentationFrame,
    selection_order: &'a [u64],
    sim: &'a Simulation,
    rules: &'a RuleSet,
    colors: &'a HouseColorMap,
    viewer: InternedId,
    /// The middle of the radar building on the cursor.
    placing: Option<[f32; 2]>,
    /// The enemy whose contact the pointer is over.
    hovered: Option<u64>,
    motion_fraction: Option<f32>,
    clock_ms: u64,
}

impl RadarCoverage {
    /// Forget the match.
    pub fn reset(&mut self) {
        *self = Self {
            ground_revision: self.ground_revision + 1,
            network_revision: self.network_revision + 1,
            focus_revision: self.focus_revision + 1,
            picture: self.picture + 1,
            ..Default::default()
        };
    }

    pub(crate) fn array_pose(&self, id: u64) -> Option<(u16, u8)> {
        self.arrays
            .get(&id)
            .map(|t| (t.displayed_bearing(), t.elevation))
    }

    /// Whether the picture changes by itself.
    pub fn in_motion(&self) -> bool {
        self.satellite.is_some()
            || self.map_changing()
            // A conventional station pulses on the ground only. Its steady
            // minimap can stay cached while the battlefield animates.
            || self.focus.as_ref().is_some_and(|f| f.selected_id.is_some() && f.idle < 1.)
            || self.arrays.values().any(Tracker::tilting)
            || self.radars.values().any(|r| r.previous_terrain.is_some())
    }

    /// A selected, working directional antenna sweeps the minimap even
    /// when its bearing is fixed and the sector contains no contacts.
    fn map_changing(&self) -> bool {
        !self.contacts.is_empty()
            || self.all.changed.is_some()
            || self
                .arrays
                .values()
                .any(|t| t.turning() || t.displayed_bearing() != t.bearing)
            || self.focus.as_ref().is_some_and(|f| {
                f.leaving
                    || f.strength < 1.0
                    || (f.idle < 1.0 && (f.idle > 0.0 || f.radar.source.sector.is_some()))
            })
    }

    /// A number that changes whenever the coverage looks different.
    pub(crate) fn picture(&self) -> u64 {
        self.picture
    }

    fn since(&self, second: f64) -> f32 {
        (self.now - second) as f32
    }

    fn update(&mut self, inputs: &Inputs<'_>) {
        let frame = inputs.sim.session().binary_frame();
        // Another match, an earlier save or another player's view.
        if frame < self.frame || self.viewer.is_some_and(|viewer| viewer != inputs.viewer) {
            self.reset();
        }
        let advanced = self.updates == 0 || self.frame != frame;
        self.frame = frame;
        self.viewer = Some(inputs.viewer);
        // A second draw of the same simulation tick is not a transmission.
        // Measure wall time between committed ticks, independent of game speed.
        let elapsed = if advanced {
            self.clock_ms
                .replace(inputs.clock_ms)
                .map_or(0, |last| inputs.clock_ms.saturating_sub(last))
                .min(100) as f32
                / 1000.0
        } else {
            0.
        };
        self.now += f64::from(elapsed);
        self.updates += 1;

        let Some(terrain) = inputs.sim.resolved_terrain() else {
            return;
        };
        let (working, aim) = radars(inputs, self);
        let ground_changed =
            (!working.is_empty() || aim.is_some()) && self.read_relief(terrain, frame);
        if ground_changed {
            self.ground_revision += 1;
        }
        let network_changed = self.follow_radars(&working, ground_changed);
        let focus_changed = self.follow_focus(aim, elapsed, ground_changed);
        if network_changed {
            self.network_revision += 1;
        }
        if focus_changed {
            self.focus_revision += 1;
        }
        self.moved |= network_changed || focus_changed;
        self.sweep.advance(self.now);
        self.follow(inputs, terrain, elapsed);
        // Recheck the assigned track against this picture. Never point at an
        // expired fix or look up the true coordinates of a radar-only contact.
        self.air_beams = self.selected_air_beams(inputs.frame).unwrap_or_default();
        // One more picture after the last movement shows where it ended.
        let moves = self.map_changing();
        if moves || self.moved {
            self.picture += 1;
        }
        self.moved = moves;
    }

    /// Read the ground again when it has changed. Ore, craters and other
    /// writes that move no ground are common, so ask at most twice a second.
    fn read_relief(&mut self, terrain: &ResolvedTerrainGrid, frame: u32) -> bool {
        let writes = (terrain.mutation_epoch(), terrain.cells_writes());
        if self.relief_writes == Some(writes)
            || (self.relief_writes.is_some()
                && frame.wrapping_sub(self.relief_frame) < 30
                && self.relief.width() == usize::from(terrain.width()))
        {
            return false;
        }
        self.relief_writes = Some(writes);
        self.relief_frame = frame;
        self.relief.read(terrain)
    }

    fn follow_radars(&mut self, working: &BTreeMap<u64, Provider>, ground_changed: bool) -> bool {
        let count = self.radars.len();
        self.radars.retain(|id, _| working.contains_key(id));
        let mut changed = count != self.radars.len();
        let mut moved = false;
        for (&id, &source) in working {
            let Some(radar) = self.radars.get_mut(&id) else {
                self.radars.insert(id, Radar::new(&self.relief, source));
                changed = true;
                continue;
            };
            let resolving = radar.previous_terrain.is_some();
            if ground_changed || radar.source != source || resolving {
                moved |= source.mobile && (radar.source != source || resolving);
                radar.relocate(&self.relief, source, ground_changed, Some(self.now));
                changed = true;
            }
        }
        if changed {
            let cover = Cover::joined(self.radars.values().map(|r| &r.cover));
            if moved {
                // A moving edge must not restart the station fade on every
                // frame. The minimap follows the same position as detection.
                self.all = Network {
                    is: cover,
                    ..Default::default()
                };
            } else {
                self.all.replace(cover, self.now);
            }
        } else if self.all.changed.is_some() && self.all.way(self.now) >= 1.0 {
            self.all.changed = None;
            self.all.was = Cover::default();
            return true;
        }
        changed
    }

    /// Snap the range to the actual footprint immediately. Easing the centre
    /// between placements can show the view from the wrong side of a cliff.
    fn follow_focus(&mut self, aim: Option<Aim>, elapsed: f32, ground_changed: bool) -> bool {
        let step = elapsed / FOCUS_SECONDS;
        let Some(aim) = aim else {
            let Some(focus) = &mut self.focus else {
                return false;
            };
            focus.leaving = true;
            focus.strength -= step;
            if focus.strength > 0.0 {
                return false;
            }
            self.focus = None;
            return true;
        };
        let idle = if aim.idle { 1.0 } else { 0.0 };
        let moved = ground_changed
            || self.focus.as_ref().is_none_or(|f| {
                f.selected_id != aim.selected_id
                    || f.radar.source != aim.source
                    || f.radar.previous_terrain.is_some()
            });
        if moved {
            let previous = self.focus.take();
            let strength = previous
                .as_ref()
                .filter(|f| f.selected_id == aim.selected_id)
                .map_or(0.0, |f| f.strength);
            let radar = if let Some(active) = aim.selected_id.and_then(|id| self.radars.get(&id)) {
                active.clone()
            } else if let Some(mut focus) = previous {
                focus
                    .radar
                    .relocate(&self.relief, aim.source, ground_changed, None);
                focus.radar
            } else {
                Radar::new(&self.relief, aim.source)
            };
            self.focus = Some(Focus {
                selected_id: aim.selected_id,
                radar,
                strength,
                idle,
                leaving: false,
            });
        }
        if let Some(focus) = &mut self.focus {
            focus.leaving = false;
            focus.strength = (focus.strength + step).min(1.0);
            focus.idle += (idle - focus.idle).clamp(-step, step);
        }
        moved
    }

    /// Follow every enemy: what is in sight, what radar reports, and what
    /// neither has any longer.
    fn follow(&mut self, inputs: &Inputs<'_>, terrain: &ResolvedTerrainGrid, elapsed: f32) {
        let frame = self.frame;
        let now = self.now;
        let fog = inputs.sim.fog();
        let interner = inputs.sim.interner();
        let playfield = inputs.sim.playfield_bounds();
        let cells = NativeCellQuery::isolated(terrain);
        self.air.clear();
        let has_arrays = !self.arrays.is_empty();
        // Resolve each active beam once. Selection controls the display,
        // never the receiver or the rate at which it supplies intelligence.
        let receivers: Vec<_> = self
            .radars
            .iter()
            .map(|(&id, radar)| Receiver {
                id,
                radar,
                swept: self.arrays.get(&id).map_or(0, |tracker| tracker.swept),
            })
            .collect();
        // Keep air measurements independent of ground pulse timing. A lock
        // has priority over another scanner sweeping through the same sky.
        let mut air_receivers = Vec::new();
        let mut locks = BTreeMap::new();
        for receiver in &receivers {
            let Some(tracker) = self.arrays.get(&receiver.id) else {
                continue;
            };
            for aircraft in tracker.tracked_aircraft().into_iter().flatten() {
                locks.insert(aircraft, (receiver.radar, tracker));
            }
            if tracker.mode == Mode::AirTrack {
                air_receivers.push((receiver.radar, tracker));
            }
        }
        let airborne = |record: &ObjectRecord| {
            has_arrays
                && !record.crashing
                && !record.category().is_structure()
                && record.high_flying
        };
        for record in inputs.frame.objects() {
            let concealed = record.seen.translucent_fog_concealed;
            if (concealed && self.radars.is_empty())
                // A civilian exterior must not disclose its unseen occupants
                // through the colour or identity of a radar return.
                || record.structure_art().is_some_and(|art| art.civilian_exterior.is_some())
                || friendly(record, inputs.viewer)
                || !record.is_object_alive()
                || record.in_limbo()
                || record.inside_transport
                || underground(record)
                || record.sinking()
                || record.is_warped_out()
                || record.warped
                || inputs
                    .sim
                    .houses()
                    .get(&record.owner())
                    .is_none_or(|house| house.multiplay_passive())
            {
                continue;
            }
            let id = record.stable_id();
            let cloaked = record
                .details()
                .cloak
                .is_some_and(|cloak| cloak.state() == 2);
            // A spy wearing another enemy's colours is still targetable.
            // Neither its actual model nor its owner's colour is public.
            if cloaked
                || record.local_look().hidden
                || record.in_tube
                || record.seen.disguised_to_observer
                || DrawState::draws_disguise(record, frame, record.seen.observer)
            {
                continue;
            }
            if !concealed {
                if !DrawState::for_entity(record, frame, 0, record.seen.observer).visible {
                    continue;
                }
                let point = record.hud.center();
                let fix = Fix {
                    at: [point.x as f32 / 256., point.y as f32 / 256., point.z as f32],
                    airborne: airborne(record),
                };
                if fix.airborne {
                    self.air.push(AirReport { id, at: fix.at });
                }
                let Some(kind) = interner.object_type_in_category(
                    record.type_ref(),
                    record.category().into(),
                    inputs.rules,
                ) else {
                    continue;
                };
                if kind.invisible || kind.invisible_in_game {
                    continue;
                }
                self.sightings.insert(
                    id,
                    Sighting {
                        shape: RadarShape {
                            kind: record.type_ref(),
                            category: record.category(),
                            voxel: record.is_voxel(),
                            color: interner
                                .try_resolve(record.owner())
                                .and_then(|name| inputs.colors.get(name).copied())
                                .unwrap_or(crate::rules::house_colors::NO_REMAP),
                            heading: record.pose.body,
                        },
                        icon: icon(record.category(), kind),
                        sample: [fix.at[0], fix.at[1]],
                        sample_frame: frame,
                        course: record.pose.body,
                        turn_frame: frame,
                        direct: Some(fix),
                        frame,
                        observed: self.updates,
                    },
                );
                continue;
            }
            let location = record.hud.center();
            let (Ok(rx), Ok(ry)) = (
                u16::try_from(location.x >> 8),
                u16::try_from(location.y >> 8),
            ) else {
                continue;
            };
            let at = [location.x, location.y].map(|at| at as f32 / 256.0);
            // Ground coverage cannot reject a plane. Most concealed
            // objects are ground units, so avoid testing them against
            // every array or tracing terrain for a non-flying object.
            use crate::rules::locomotor_type::LocomotorKind;
            let lock = locks.get(&id).copied();
            let search = !air_receivers.is_empty()
                && (record.category().is_aircraft()
                    || matches!(
                        record.locomotor,
                        Some(LocomotorKind::Fly | LocomotorKind::Jumpjet | LocomotorKind::Rocket)
                    ));
            let can_fly = (lock.is_some() || search) && airborne(record);
            if !can_fly && !self.all.is.sees(at) {
                continue;
            }
            let Some(object) = interner.object_type(record.type_ref(), inputs.rules) else {
                continue;
            };
            if radar_invisible(record, object, inputs.rules)
                // Gap generators write to the projected shroud lattice. Check
                // the floor at its actual elevation, allowing explored fog.
                || !fog.shows_objects_to(inputs.viewer, rx, ry, false, Some(terrain))
                // The picture kept of a building already stands there.
                || fog.is_object_fogged(inputs.viewer, id)
                // Reinforcements wait outside the playable map.
                || !radar_fresh_mode_one_membership(record, playfield, Some(&cells))
            {
                continue;
            }
            // Only eligible contacts reach this point. Keep the same fog,
            // cloaking, jamming and visibility gates for both kinds of radar.
            let air_return = if can_fly {
                let position = [at[0], at[1], location.z as f32];
                lock.into_iter()
                    .chain(air_receivers.iter().copied())
                    .find(|(radar, tracker)| {
                        tracker.receives_air(radar.source.emitter, &self.relief, id, position)
                    })
            } else {
                None
            };
            let (reading, receiver) = if let Some((radar, _)) = air_return {
                (Reading::Live, radar)
            } else if let Some(result) = self.sweep.read(id, at, &receivers, self.updates) {
                result
            } else {
                continue;
            };
            let mut identified = self.sightings.get_mut(&id);
            let out_of_sight = identified
                .as_ref()
                .map(|seen| frame.wrapping_sub(seen.frame));
            let handoff = identified.as_mut().and_then(|seen| seen.direct.take());
            // Visibility and coverage are authoritative every frame. Only a
            // still-eligible, radar-only estimate may wait for the next pass.
            let fix = if reading == Reading::Wait {
                if let Some(mark) = self.contacts.get_mut(&id).filter(|m| m.goes.is_none()) {
                    if self
                        .radars
                        .values()
                        .any(|r| r.cover.sees([mark.at[0], mark.at[1]]))
                    {
                        mark.reported = self.updates;
                        if let Some(seen) = identified {
                            seen.observed = self.updates;
                            // A held echo can finish turning, but supplies no
                            // new position for measuring the next course.
                            seen.turn_toward_course(frame);
                        }
                        // A held mark can stay on the ground picture, but it
                        // is not confirmation of continued flight.
                        mark.airborne = false;
                    }
                    continue;
                }
                // Bridge a loss of direct vision with the last visible fix,
                // never with the hidden unit's new position or flight state.
                let Some(last) = handoff.filter(|f| {
                    self.radars
                        .values()
                        .any(|r| r.cover.sees([f.at[0], f.at[1]]))
                }) else {
                    continue;
                };
                last
            } else {
                let onset =
                    out_of_sight.map_or(1.0, |frames| (frames as f32 / DRIFT_ONSET).min(1.0));
                let [ox, oy] = drift(id, frame).map(|offset| offset * onset);
                // Keep measurement error on the observed side of a cliff.
                Fix {
                    at: if let Some((radar, tracker)) = air_return {
                        let emitter = radar.source.emitter;
                        let reach = tracker.air_reach();
                        // Air measurements drift at flight height. Keep the
                        // estimate in range without snapping it to the ground.
                        let mut sample = [at[0], at[1], location.z as f32];
                        for i in (1..=6).rev() {
                            let t = i as f32 / (6. * 256.);
                            let candidate = [at[0] + ox * t, at[1] + oy * t, sample[2]];
                            if emitter.distance([candidate[0], candidate[1]]) <= reach
                                && emitter.clear_to_air(&self.relief, candidate)
                            {
                                sample = candidate;
                                break;
                            }
                        }
                        sample
                    } else {
                        receiver.cover.estimate(
                            &self.relief,
                            at,
                            location.z as f32,
                            [ox / 256.0, oy / 256.0],
                        )
                    },
                    airborne: can_fly || airborne(record),
                }
            };
            let place = fix.at;
            let color = identified.as_ref().map_or_else(
                || {
                    interner
                        .try_resolve(record.owner())
                        .and_then(|name| inputs.colors.get(name).copied())
                        .unwrap_or(crate::rules::house_colors::NO_REMAP)
                },
                |seen| seen.shape.color,
            );

            let contact = self.contacts.entry(id).or_insert(Contact {
                at: place,
                airborne: fix.airborne,
                color: [0.0; 3],
                icon: ContactIcon::Unknown,
                // An enemy that just left the player's sight turns into its
                // mark; one that radar finds drops in.
                came: match out_of_sight {
                    Some(..=8) => now - 0.15,
                    _ => now,
                },
                echo: None,
                goes: None,
                hover: 0.0,
                reported: 0,
            });
            // Never interpolate from an old, broken track, even if its
            // marker is still fading when the next radar echo arrives.
            if contact.goes.is_some() {
                contact.at = place;
                contact.came = now;
            }
            contact.reported = self.updates;
            contact.goes = None;
            contact.color = contact_color(crate::rules::house_colors::house_text_rgb(
                &inputs.rules.color_schemes,
                color,
            ));
            contact.icon = identified
                .as_ref()
                .map_or(ContactIcon::Unknown, |seen| seen.icon);
            let jumped = (0..2).any(|axis| (place[axis] - contact.at[axis]).abs() > 3.0);
            contact.echo = (reading == Reading::Sample).then_some(now);
            let share = if jumped || reading != Reading::Live {
                1.0
            } else {
                1.0 - (-elapsed / FOLLOW_SECONDS).exp()
            };
            for axis in 0..3 {
                contact.at[axis] += (place[axis] - contact.at[axis]) * share;
            }
            contact.airborne = fix.airborne && reading != Reading::Wait;
            if let Some(seen) = identified {
                seen.observed = self.updates;
                if reading == Reading::Wait {
                    seen.turn_toward_course(frame);
                } else {
                    seen.follow_mark(contact.at, frame);
                }
            }
            if contact.airborne {
                self.air.push(AirReport { id, at: contact.at });
            }
        }
        self.sweep.end_frame(self.updates);
        // Losing both kinds of observation immediately breaks identification,
        // even if a fading mark is still on screen.
        self.sightings
            .retain(|_, seen| seen.observed == self.updates);
        for (id, contact) in &mut self.contacts {
            if contact.reported != self.updates && contact.goes.is_none() {
                let sighted = self
                    .sightings
                    .get(id)
                    .is_some_and(|seen| seen.frame == frame);
                contact.goes = Some((
                    now,
                    if sighted {
                        SIGHTED_SECONDS
                    } else {
                        LOST_SECONDS
                    },
                ));
            }
            let light = if inputs.hovered == Some(*id) {
                elapsed / 0.08
            } else {
                -elapsed / 0.15
            };
            contact.hover = (contact.hover + light).clamp(0.0, 1.0);
        }
        self.contacts.retain(|_, contact| {
            contact
                .goes
                .is_none_or(|(second, takes)| ((now - second) as f32) < takes)
        });
    }

    /// Show the group member actually tracking a plane, preferring the
    /// lead when several do. The order of command stays unchanged.
    fn display_array(&self, lead: u64) -> Option<(u64, &Tracker)> {
        let tracker = self.arrays.get(&lead)?;
        if self.controls.current == Some(lead)
            && !tracker.following_air()
            && self.controls.selection.len() > 1
            && let Some(active) = self.controls.selection.iter().find_map(|&id| {
                self.arrays
                    .get(&id)
                    .filter(|t| t.following_air())
                    .map(|t| (id, t))
            })
        {
            return Some(active);
        }
        Some((lead, tracker))
    }

    fn selected_air_beams(
        &self,
        frame: &PresentationFrame,
    ) -> Option<[Option<AirBeam>; MAX_AIR_TRACKS]> {
        let focus = self.focus.as_ref().filter(|f| !f.leaving)?;
        let (id, tracker) = self.display_array(focus.selected_id?)?;
        let source = self.radars.get(&id)?.source;
        if !tracker.following_air() {
            return None;
        }
        let vehicle = frame.object(id)?;
        let [x, y] = source.emitter.center;

        // Approximate the centre of the array face in leptons. The hull
        // carries the bearing ring, while pitch and yaw move the panel.
        let hull = steering::bearing_axis(vehicle.primary_facing);
        let axis = steering::bearing_axis(tracker.displayed_bearing());
        let (sin, cos) = f32::from(tracker.elevation).to_radians().sin_cos();
        let forward = 25. + 14. * cos - 54. * sin;
        let height = 131. + 54. * cos + 14. * sin;
        let origin = [
            x + (forward * axis[0] - 26. * hull[0]) / 256.,
            y + (forward * axis[1] - 26. * hull[1]) / 256.,
            (vehicle.hud.center().z as f32 + height) / 256.,
        ];
        // Opposing tracks can both be side-on to the shared panel even
        // after it finishes turning. Keep each valid lock visible.
        let min_strength = if tracker.air_track_count() > 1 {
            0.6
        } else {
            0.
        };
        Some(tracker.tracked_aircraft().map(|slot| {
            let aircraft = slot?;
            let fix = self.air.iter().find(|report| report.id == aircraft)?;
            let [tx, ty, tz] = fix.at;
            if source.emitter.distance([tx, ty]) > tracker.air_reach() {
                return None;
            }
            // Electronic steering follows the report while the panel turns.
            let delta = [tx - origin[0], ty - origin[1], tz / 256. - origin[2]];
            let range = delta[0].hypot(delta[1]).hypot(delta[2]);
            let facing = ((axis[0] * delta[0] + axis[1] * delta[1]) * cos + sin * delta[2])
                / range.max(0.01);
            let strength = smooth((facing - 0.08) / 0.32).max(min_strength);
            (strength > 0. && range > 0.25).then_some(AirBeam {
                origin,
                contact: [tx, ty, tz / 256.],
                strength,
            })
        }))
    }

    fn air_only(&self) -> bool {
        self.focus
            .as_ref()
            .and_then(|focus| focus.selected_id)
            .and_then(|id| self.display_array(id))
            .is_some_and(|(_, tracker)| tracker.air_only())
    }

    pub(super) fn moment(&self) -> CoverageMoment {
        let selection = self.focus.as_ref().and_then(|focus| {
            focus.selected_id?;
            let source = focus.radar.source;
            let air_only = self.air_only();
            let axis = source.sector.map_or([0.; 2], |sector| sector.axis());
            let cycles = if source.sector.is_some() && !air_only {
                ARRAY_PULSE_CYCLES
            } else {
                1.
            };
            Some(SelectedRadar {
                air_beams: self.air_beams,
                air_only,
                center: source.emitter.center,
                axis,
                ground_axis: source.drawn_bearing.map_or(axis, steering::bearing_axis),
                half_angle: source.sector.map_or(0., |sector| sector.half_angle()),
                sweep_radius: self.sweep.radius_at(source.reach()),
                pulse_phase: (self.now / PULSE_SECONDS % cycles) as f32,
            })
        });
        let focus_strength = self.focus.as_ref().map_or(0.0, |f| smooth(f.strength));
        let directional = selection.is_some_and(|radar| radar.half_angle > 0.);
        let overview = directional
            || (!self.arrays.is_empty()
                && self
                    .focus
                    .as_ref()
                    .and_then(|f| f.selected_id)
                    .is_some_and(|id| self.radars.contains_key(&id)));
        let network_strength = if self.controls.pinned && (overview || self.focus.is_none()) {
            1.0
        } else if overview {
            focus_strength
        } else {
            0.0
        };
        CoverageMoment {
            selection,
            satellite: self.satellite,
            network_strength,
            mobile_network: !self.arrays.is_empty() || directional,
            change: self.all.way(self.now),
            focus_strength,
            focus_idle: self.focus.as_ref().map_or(0.0, |f| f.idle),
        }
    }

    // Match picking to the air-only picture. Keep the network's reports
    // intact for other stations and for resuming ground search.
    fn displayed_contacts(&self) -> impl Iterator<Item = (&u64, &Contact)> {
        let air_only = self.air_only();
        self.contacts
            .iter()
            .filter(move |(_, mark)| !air_only || mark.airborne)
    }

    /// Markers can fade after contact ends, but identification and the
    /// corresponding model end immediately, including on reacquisition.
    pub(crate) fn echoes(
        &self,
        viewer: InternedId,
    ) -> impl Iterator<Item = (u64, [f32; 3], RadarShape)> + '_ {
        self.displayed_contacts().filter_map(move |(&id, mark)| {
            if self.viewer != Some(viewer) || mark.goes.is_some() || mark.reported != self.updates {
                return None;
            }
            let known = self.sightings.get(&id)?;
            (known.direct.is_none() && known.shape.category.is_foot()).then_some((
                id,
                mark.at,
                known.shape,
            ))
        })
    }

    fn instances(&self) -> Vec<ContactInstance> {
        let mut out: Vec<_> = self
            .displayed_contacts()
            .map(|(_, contact)| {
                let [r, g, b] = contact.color;
                let age = self.since(contact.came);
                let goes = contact
                    .goes
                    .map_or(1.0, |(second, takes)| 1.0 - self.since(second) / takes);
                ContactInstance {
                    at: [
                        contact.at[0],
                        contact.at[1],
                        contact.at[2] / GROUND_LEVEL_HEIGHT_LEPTONS as f32,
                    ],
                    icon: contact.icon as u32,
                    color: [r, g, b, (0.2 + age / 0.06).min(1.0) * goes.clamp(0.0, 1.0)],
                    age,
                    hover: contact.hover,
                    echo: contact
                        .echo
                        .map_or(0., |when| 1. - smooth(self.since(when) / 0.34)),
                }
            })
            .collect();
        // The nearest lies over the others, and one under the pointer over all.
        out.sort_by(|a, b| {
            a.hover
                .total_cmp(&b.hover)
                .then((a.at[0] + a.at[1]).total_cmp(&(b.at[0] + b.at[1])))
        });
        out
    }

    /// Where each contact that stands for an enemy shows, in world pixels.
    fn anchors(&self) -> impl Iterator<Item = (u64, [f32; 2], [f32; 2])> + '_ {
        self.displayed_contacts()
            .filter(|(_, contact)| contact.goes.is_none())
            .map(|(&id, contact)| {
                let [x, y, height] = contact.at;
                (id, world_point([x, y], height), [x, y])
            })
    }
}

/// The radar the player places or has selected.
#[derive(Clone, Copy, Debug)]
struct Aim {
    selected_id: Option<u64>,
    source: Provider,
    idle: bool,
}

fn friendly(record: &ObjectRecord, viewer: InternedId) -> bool {
    record.owner() == viewer || record.seen.observer.owner_is_allied
}

fn underground(record: &ObjectRecord) -> bool {
    record.in_tube || record.tunnel().is_some_and(|tunnel| tunnel.underground())
}

/// Whether an enemy never shows on radar, by the rules the minimap follows.
fn radar_invisible(record: &ObjectRecord, object: &ObjectType, rules: &RuleSet) -> bool {
    let enemies = !rules.phobos()
        || object
            .radar_invisible_to_house
            .contains(AffectedHouse::ENEMIES);
    object.radar_invisible && enemies
        || object.underwater
        || object.invisible
        || object.invisible_in_game
        || has_weapon_ability(
            record.veterancy().rank_kind(),
            object,
            Ability::RadarInvisible,
        )
}

/// The player's and its allies' radars that work, and the one to focus on.
fn radars(inputs: &Inputs<'_>, view: &mut RadarCoverage) -> (BTreeMap<u64, Provider>, Option<Aim>) {
    let mut vehicles = Vec::new();
    let mut selected = None;
    view.controls.selection.clear();
    let mut selected_count = 0;
    let mut working = BTreeMap::new();
    let mut aim = inputs.placing.map(|center| Aim {
        selected_id: None,
        source: Provider {
            emitter: Emitter { center },
            mobile: false,
            sector: None,
            drawn_bearing: None,
        },
        idle: false,
    });
    let terrain = inputs.sim.resolved_terrain().map(NativeCellQuery::isolated);
    for record in inputs.frame.objects() {
        if record.selected && record.is_object_alive() && !record.in_limbo() {
            selected_count += 1;
        }
        let mobile = match record.category() {
            EntityCategory::Structure => false,
            EntityCategory::Unit => true,
            _ => continue,
        };
        if !record.is_object_alive() || record.in_limbo() || !friendly(record, inputs.viewer) {
            continue;
        }
        let Some(object) = inputs
            .sim
            .interner()
            .object_type(record.type_ref(), inputs.rules)
            .filter(|object| object.radar)
        else {
            continue;
        };
        // A vehicle relays its owner's radar from the ground cell it occupies.
        // Passengers and reinforcements outside the map have no footprint.
        if mobile
            && (record.health.current() <= 0
                || record.inside_transport
                || underground(record)
                || record.on_carryall
                || record.is_falling_down()
                || record.crashing
                || record.is_warping_in()
                || record.sinking()
                || !radar_fresh_mode_one_membership(
                    record,
                    inputs.sim.playfield_bounds(),
                    terrain.as_ref(),
                ))
        {
            continue;
        }
        // An operational second tower can keep the house radar online
        // while this individual provider is being jammed.
        let ready = mobile
            || (record.building_online()
                && !record.building_up()
                && !record.building_down()
                && !record.in_construction_bstate());
        let works = ready
            && !record.radar_jammed
            && !record.is_under_emp()
            && !record.is_warped_out()
            && !record.warped
            && crate::sim::radar::has_radar_for_owner(
                inputs.sim,
                inputs.rules,
                inputs.sim.interner().resolve(record.owner()),
            );
        let center = record.hud.center();
        let emitter = Emitter {
            center: [center.x, center.y].map(|at| at as f32 / 256.0),
        };
        let source = Provider {
            emitter,
            mobile,
            sector: None,
            drawn_bearing: None,
        };
        if works {
            working.insert(record.stable_id(), source);
        }
        if record.selected && aim.is_none() {
            selected = Some(record.stable_id());
            aim = Some(Aim {
                selected_id: selected,
                source,
                idle: !works,
            });
        }
        // Only explicitly directional, unarmed panels take control of a
        // turret. Weapon aim and ordinary radar stations stay untouched.
        if mobile && object.is_directional_radar() {
            if record.selected && record.owner() == inputs.viewer && inputs.placing.is_none() {
                view.controls.selection.push(record.stable_id());
            }
            let id = record.stable_id();
            let create = || {
                Tracker::new(
                    record.owner(),
                    record.primary_facing,
                    view.frame,
                    object.radar_arc,
                )
            };
            let tracker = view.arrays.entry(id).or_insert_with(create);
            if tracker.owner != record.owner() {
                *tracker = create();
            }
            let phase = inputs.motion_fraction.filter(|_| {
                inputs
                    .rules
                    .loaded_voxel_model(&object.id)
                    .is_some_and(|model| model.declared_model().is_some())
            });
            vehicles.push((record, source, works, phase));
        }
    }

    // Direct additions and saved groups can deliberately mix types. Never
    // open the radar console or highlight a beam over a mixed combat selection.
    if !view.controls.selection.is_empty() && selected_count != view.controls.selection.len() {
        view.controls.selection.clear();
        selected = None;
        aim = None;
    }
    view.controls
        .resolve(inputs.selection_order, &mut view.arrays);
    if let Some(id) = view.controls.current {
        selected = Some(id);
    }
    // Manual orders and ongoing sweeps have priority. Within each group
    // resolve in stable order. Only the later truck yields a duplicate aim.
    vehicles.sort_by_key(|(record, ..)| {
        let id = record.stable_id();
        let automatic = view
            .arrays
            .get(&id)
            .is_none_or(|t| t.mode == Mode::Auto && !t.scanning());
        (automatic, id)
    });
    let mut assignments = Vec::with_capacity(vehicles.len());
    for (record, mut source, online, phase) in vehicles {
        let id = record.stable_id();
        let Some(tracker) = view.arrays.get_mut(&id) else {
            continue;
        };
        let center = source.emitter.center;
        let base = if online && !tracker.linked() {
            working
                .values()
                .filter(|r| !r.mobile)
                .min_by(|a, b| {
                    a.emitter
                        .distance(center)
                        .total_cmp(&b.emitter.distance(center))
                })
                .map(|r| r.emitter.center)
        } else {
            None
        };
        // Direct sight and already published radar estimates are the only
        // intelligence available to this vehicle. A fading mark is stale.
        // Reuse the stationary antenna's full terrain mask. A report from
        // another receiver behind a ridge cannot be picked up from this cell.
        let terrain = view
            .radars
            .get(&id)
            .filter(|r| r.source.origin() == source.origin())
            .and_then(|r| r.terrain.as_deref());
        let reports = view
            .contacts
            .iter()
            .filter(|(_, c)| c.goes.is_none())
            .map(|(&id, c)| (id, [c.at[0], c.at[1]]))
            .chain(
                view.sightings
                    .iter()
                    .filter_map(|(&id, s)| s.direct.map(|f| (id, [f.at[0], f.at[1]]))),
            );
        source.sector = Some(tracker.steer(
            Situation {
                frame: view.frame,
                now: view.now,
                online,
                route: steering::course(record, center),
                base,
                emitter: source.emitter,
                neighbours: &assignments,
                terrain,
                relief: Some(&view.relief),
                altitude: record.hud.center().z as f32,
                air: &view.air,
            },
            reports,
        ));
        if online {
            assignments.push(tracker.assignment(source.emitter, terrain));
        }
        tracker.seen = view.updates;
        // The selected station is also in the allied field. Draw both at
        // the same angle so it never paints a second edge ahead of itself.
        source.drawn_bearing = tracker.present_turn(phase);
        if online {
            working.insert(id, source);
        }
        if selected == Some(id) {
            aim = Some(Aim {
                selected_id: selected,
                source,
                idle: !online,
            });
        }
    }
    // Transports may remove the passenger from the display list altogether.
    // Check the living unit, never its hidden position, before forgetting orders.
    view.arrays.retain(|&id, tracker| {
        if tracker.seen == view.updates {
            return true;
        }
        if tracker.owner != inputs.viewer {
            return false;
        }
        let Some(unit) = inputs.frame.object(id) else {
            return false;
        };
        if !unit.is_object_alive()
            || unit.dying
            || unit.owner() != tracker.owner
            || !inputs
                .sim
                .interner()
                .object_type(unit.type_ref(), inputs.rules)
                .is_some_and(|kind| kind.is_directional_radar())
        {
            return false;
        }
        tracker.stow(view.frame);
        true
    });
    if !view
        .arrays
        .values()
        .any(|tracker| tracker.owner == inputs.viewer)
    {
        view.controls.pinned = false;
    }
    (working, aim)
}

fn icon(category: EntityCategory, object: &ObjectType) -> ContactIcon {
    match category {
        EntityCategory::Infantry => ContactIcon::Infantry,
        EntityCategory::Structure => ContactIcon::Building,
        EntityCategory::Aircraft => ContactIcon::Aircraft,
        EntityCategory::Unit if object.naval => ContactIcon::Ship,
        EntityCategory::Unit => ContactIcon::Vehicle,
    }
}

/// Where a contact shows beside the enemy it stands for, in leptons: on its
/// way from one random place to the next.
fn drift(id: u64, frame: u32) -> [f32; 2] {
    // Each contact turns at a time of its own.
    let clock = u64::from(frame) + scatter(id) % u64::from(DRIFT_FRAMES);
    let leg = clock / u64::from(DRIFT_FRAMES);
    let way = smooth((clock % u64::from(DRIFT_FRAMES)) as f32 / DRIFT_FRAMES as f32);
    let place = |leg: u64| {
        let bits = scatter(id ^ leg.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let turn = (bits & 0xFFFF) as f32 / 65_536.0 * std::f32::consts::TAU;
        let far = ((bits >> 16 & 0xFFFF) as f32 / 65_536.0).sqrt() * DRIFT_REACH;
        [turn.cos() * far, turn.sin() * far]
    };
    let (from, to) = (place(leg), place(leg + 1));
    [0, 1].map(|axis| from[axis] + (to[axis] - from[axis]) * way)
}

/// Well mixed bits of a number (SplitMix64's finalizer).
fn scatter(value: u64) -> u64 {
    let mut bits = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    bits = (bits ^ bits >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    bits = (bits ^ bits >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    bits ^ bits >> 31
}

/// A way of 0..1 that sets off and arrives gently.
fn smooth(way: f32) -> f32 {
    let way = way.clamp(0.0, 1.0);
    way * way * (3.0 - 2.0 * way)
}

/// A house's colour as its contacts show it, linear. Dark ones are lifted:
/// they have to stand out from fogged ground.
fn contact_color(rgb: [u8; 3]) -> [f32; 3] {
    let color = rgb.map(|byte| linear(f32::from(byte) / 255.0));
    let light = 0.2126 * color[0] + 0.7152 * color[1] + 0.0722 * color[2];
    let lift = (0.2 - light).max(0.0);
    color.map(|part| part + (1.0 - part) * lift)
}

fn linear(encoded: f32) -> f32 {
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Bring the coverage up to this picture's frame and upload what it draws.
pub(crate) fn present(state: &mut GameRenderCtx<'_>, clock_ms: u64, camera: CameraUniform) {
    let enabled = state.config.radar_coverage_enabled();
    let satellite = state
        .match_state
        .sim_runtime
        .presentation()
        .and_then(|runtime| {
            let sim = &runtime.simulation;
            let viewer = sim.session().active_player_view_house()?;
            sim.fog()
                .satellite_pass(viewer)
                .map(|pass| pass.projected())
        });
    let active = state.match_state.match_presentation.radar_coverage_mut();
    if active.updates == 0 && active.satellite.is_none() {
        // Loading a match resets the CPU picture, but the renderer and its
        // texture revisions can outlive it, even with only a satellite pass.
        state.renderer.radar_coverage.clear();
        if !enabled && satellite.is_none() {
            return;
        }
    }
    let mut coverage = std::mem::take(active);
    let shown = enabled
        && !state.match_state.sandbox_full_visibility()
        && update(state, &mut coverage, clock_ms);
    if !shown && coverage.updates > 0 {
        coverage.reset();
    }
    if satellite != coverage.satellite {
        coverage.satellite = satellite;
        coverage.picture += 1;
    }
    let renderer = &mut state.renderer;
    let ui_scale = renderer.frame_scale(state.frontend.screen);
    // Contacts keep their size zoomed far out and grow a little zoomed in.
    let wheel = state.match_state.input.zoom_level().clamp(0.5625, 2.0);
    let icon_radius = ICON_RADIUS * ui_scale * wheel.sqrt();
    if shown || satellite.is_some() {
        renderer.radar_coverage.prepare(
            renderer.gpu.device(),
            renderer.gpu.queue(),
            CoverageView::battlefield(&camera, ui_scale, icon_radius),
            coverage.moment(),
            [
                coverage.all.was.field(coverage.network_revision),
                coverage.all.is.field(coverage.network_revision),
                coverage.focus.as_ref().map_or_else(
                    || Cover::empty_field(coverage.focus_revision),
                    |focus| focus.radar.cover.field(coverage.focus_revision),
                ),
            ],
            coverage.relief.heights(coverage.ground_revision),
            &coverage.instances(),
        );
    } else {
        renderer.radar_coverage.clear();
    }
    let presentation = &mut state.match_state.match_presentation;
    presentation
        .effects_mut()
        .unit_motion_mut()
        .set_radar_contacts(
            coverage.anchors(),
            (icon_radius + ICON_GRAB * ui_scale) / camera.zoom,
        );
    *presentation.radar_coverage_mut() = coverage;
}

/// Whether this match shows the coverage; what it shows is then up to date.
fn update(state: &GameRenderCtx<'_>, coverage: &mut RadarCoverage, clock_ms: u64) -> bool {
    let world = &state.match_state;
    let Some(runtime) = world.sim_runtime.presentation() else {
        return false;
    };
    let sim = &runtime.simulation;
    if sim.session().game_mode() != ScenarioGameMode::Skirmish {
        return false;
    }
    let (Some(viewer), Some(frame)) = (
        sim.session().active_player_view_house(),
        world.match_presentation.frame(world.sim_runtime),
    ) else {
        return false;
    };
    if world.presentation_paused(state.frontend.screen)
        || (state.platform.focus.pauses_on_focus_loss() && !state.platform.focus.application_active())
    {
        // Keep the last picture and discard paused wall time, including a
        // pause that received no redraws between its start and its end.
        coverage.clock_ms = None;
        return coverage.viewer == Some(viewer);
    }
    let rules = &runtime.resources.rules;
    let placing = world
        .input
        .building_placement_issuer()
        .and_then(|_| rules.object(world.input.armed_building_type()?))
        .filter(|object| object.radar)
        .filter(|_| !crate::app::input::camera::cursor_outside_map(world.input, world.sim_runtime))
        .map(|object| {
            let cursor = crate::app::input::camera::screen_point_to_world_cell(
                world.input,
                world.sim_runtime,
                world.input.cursor_x(),
                world.input.cursor_y(),
            );
            let (rx, ry) = object.foundation.placement_origin_at_cursor(cursor);
            let (width, height) = object.foundation.dimensions();
            [
                f32::from(rx) + f32::from(width) * 0.5,
                f32::from(ry) + f32::from(height) * 0.5,
            ]
        });
    coverage.update(&Inputs {
        frame: &frame,
        selection_order: world.input.selection_order(),
        sim,
        rules,
        colors: world.match_presentation.effective_house_color_map(),
        viewer,
        placing,
        hovered: match world.input.last_hover() {
            Some(HoverObject::Contact(target)) => Some(target.stable_id),
            _ => None,
        },
        motion_fraction: world
            .match_presentation
            .effects()
            .unit_motion()
            .draw_fraction(),
        clock_ms,
    });
    true
}

#[cfg(all(test, tests_app_presentation))]
mod tests;
