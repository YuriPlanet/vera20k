//! The Display members of one [`PresentationFrame`], each filed once under
//! the store that holds it, and each record's screen span.
//!
//! A draw walks the Display members in Tactical's order twice: the object
//! loop (`render::build_instances`) and the effects loop
//! (`instances::build_display_effect_instances`). Asking every store about
//! every member, and reading every record to cull it, made each draw a walk
//! of the whole map. The frame's world cannot change while the frame lives,
//! so the frame files its members once
//! ([`PresentationFrame::display_members`]) and every draw of it reads the
//! same table. Each effect keeps the point its draw is tested at, so a draw
//! passes an effect off the view by before asking its store.

use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::app::presentation::instances::PassByWindow;
use crate::app::presentation::instances::{AnimDrawPoint, anim_screen_point};
use crate::map::entities::EntityCategory;
use crate::sim::particles::DisplayParticlePlace;
use crate::sim::world::Simulation;
use crate::sim::world::display_layers::{DisplayLayer, DrawSlot};
use crate::util::lookup_hash::LookupMap;

pub(crate) use crate::app::types::ScreenSpan;

pub(crate) fn screen_span_of(record: &ObjectRecord) -> ScreenSpan {
    // `RenderPose::read` took this point from
    // `locomotor_visual::screen_position`, where every visitor culls
    // from. An IonBlast lifts the point infantry are drawn at and every
    // object is picked at by `visual_lift`, which may be negative.
    let [x, y] = record.pose.screen;
    let lifted = y - record.pose.visual_lift;
    let (top, bottom) = (y.min(lifted), y.max(lifted));
    if record.category() != EntityCategory::Aircraft {
        return ScreenSpan { x, top, bottom };
    }
    // An aircraft's shadow lies on the ground straight below it
    // (`aircraft_shadow::pose`), a rocket's lower again by its height:
    // never past twice the body's height above its Z = 0 point.
    let [world_x, world_y] =
        crate::sim::movement::ground_pose::position_world_xy(&record.position);
    let (_, ground) = crate::util::lepton::absolute_leptons_to_screen(world_x, world_y, 0);
    ScreenSpan {
        x,
        top: top.min(ground),
        bottom: bottom.max(2.0 * ground - y),
    }
}

/// A Display member the object loop draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ObjectMember {
    pub layer: DisplayLayer,
    pub id: u64,
    pub kind: ObjectKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ObjectKind {
    /// An object with a record: its slot in the frame
    /// ([`PresentationFrame::record_at`]) and its span.
    Record { slot: u32, span: ScreenSpan },
    /// A Bullet.
    Bullet,
    /// A piece of debris (a VoxelAnim).
    Debris,
}

/// A worker keeps its own part of the sorted display list. Nearby
/// Ground members usually occupy a narrow band. Include every shadow
/// and lift in the band, even if the body lies outside the view.
#[derive(Clone, Debug)]
struct ObjectRun {
    members: Vec<ObjectMember>,
    top: f32,
    bottom: f32,
}

impl ObjectRun {
    fn push(&mut self, member: ObjectMember) {
        if let ObjectKind::Record { span, .. } = member.kind {
            self.top = self.top.min(span.top);
            self.bottom = self.bottom.max(span.bottom);
        } else {
            // Bullets and debris use their own projection checks.
            self.top = f32::NEG_INFINITY;
            self.bottom = f32::INFINITY;
        }
        self.members.push(member);
    }
}

/// A Display member the effects loop draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EffectMember {
    pub id: u64,
    pub kind: EffectKind,
}

/// An effect's kind and where its draw is tested against the view, in world
/// screen pixels before the camera; `None` where it draws nothing this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EffectKind {
    /// Where its DrawIt draws; `None` while it is delayed or has no
    /// coordinate.
    Anim(Option<AnimDrawPoint>),
    Spotlight([f32; 2]),
    /// `None` in limbo.
    ParticleSystem(Option<[f32; 2]>),
    Particle(DisplayParticlePlace, Option<[f32; 2]>),
}

impl EffectMember {
    /// The point the effects loop tests against the view
    /// (`LocalTacticalView::contains_world_point`) before it asks any store.
    pub(crate) fn point(&self) -> Option<[f32; 2]> {
        match self.kind {
            EffectKind::Anim(draw) => draw.map(|draw| draw.center),
            EffectKind::Spotlight(point) => Some(point),
            EffectKind::ParticleSystem(point) | EffectKind::Particle(_, point) => point,
        }
    }
}

fn screen_point(x: i32, y: i32, z: i32) -> [f32; 2] {
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
    [x, y]
}

/// One frame's Display members in Tactical's order, split by the loop that
/// draws them. Terrain objects, which neither loop draws, are left out.
#[derive(Clone, Debug, Default)]
pub struct DisplayMembers {
    objects: Vec<ObjectRun>,
    effects: Vec<EffectMember>,
    /// Where each Display particle is kept, for a reader that asks by id.
    particles: LookupMap<u64, DisplayParticlePlace>,
}

impl DisplayMembers {
    /// `sim`'s Display members, filed. `sim` is the world `frame` was
    /// captured from. The worker pool files them a run at a time, and the
    /// runs join in order, so each loop's members keep Tactical's order.
    /// The caller also files a share before lending the tick.
    pub(crate) fn of(frame: &PresentationFrame, sim: &Simulation) -> Self {
        let systems = sim.particle_systems();
        let particles: LookupMap<_, _> = systems
            .display_particle_places()
            .chain(systems.presented_particle_places())
            .collect();
        let runs: Vec<_> = frame.display_order().slots().chunks(FILED_RUN).collect();
        let filed = crate::sim::parallel::map(&runs, |run| file_run(frame, sim, &particles, run));
        let mut objects = Vec::with_capacity(filed.len());
        let mut effects = Vec::with_capacity(filed.iter().map(|(_, effects)| effects.len()).sum());
        for (run_objects, run_effects) in filed {
            objects.push(run_objects);
            effects.extend(run_effects);
        }
        // The presentation anims hold no Display slot; they follow every
        // member here, and the draw order places each in its own layer
        // (`NativeDisplayOrder::from_world`).
        for (id, _) in sim.presentation_anims() {
            if let Some(anim) = sim.anim(id) {
                effects.push(EffectMember {
                    id,
                    kind: EffectKind::Anim(anim_screen_point(frame, anim, id)),
                });
            }
        }
        // So do the presentation particle systems and their particles
        // (`ParticleSystemStore::presented_systems`), which never enter Limbo.
        for (system, body) in systems.presented_systems() {
            let at = body.coords();
            effects.push(EffectMember {
                id: system,
                kind: EffectKind::ParticleSystem(Some(screen_point(at.x, at.y, at.z))),
            });
            for (index, particle) in body.particles().iter().enumerate() {
                let at = particle.coords();
                effects.push(EffectMember {
                    id: particle.stable_id(),
                    kind: EffectKind::Particle(
                        DisplayParticlePlace::InSystem { system, index },
                        Some(screen_point(at.x, at.y, at.z)),
                    ),
                });
            }
        }
        Self {
            objects,
            effects,
            particles,
        }
    }

    /// Visit runs in the original order, including every layer for picking.
    pub(crate) fn objects(
        &self,
        window: Option<PassByWindow>,
    ) -> impl Iterator<Item = &ObjectMember> {
        self.objects.iter().filter(move |run| {
            let reaches = window.is_none_or(|view| view.reaches_band(run.top, run.bottom));
            debug_assert!(reaches || run.members.iter().all(|member| {
                matches!(member.kind, ObjectKind::Record {span,..} if !window.unwrap().reaches(span))
            }));
            reaches
        }).flat_map(|run| &run.members)
    }

    /// Record ids and screen spans in Display encounter order, for `entity_pick`
    /// pre-filtering without naming `PresentationFrame` or `DisplayMembers`.
    pub fn pick_spans(&self) -> impl Iterator<Item = (&u64, ScreenSpan)> {
        self.objects(None).filter_map(|member| match member.kind {
            ObjectKind::Record { span, .. } => Some((&member.id, span)),
            ObjectKind::Bullet | ObjectKind::Debris => None,
        })
    }

    /// The Anims, spotlights, particle systems and particles.
    pub(crate) fn effects(&self) -> &[EffectMember] {
        &self.effects
    }

    /// Where Display particle `id` is kept, if it is one.
    pub(crate) fn particle_place(&self, id: u64) -> Option<DisplayParticlePlace> {
        self.particles.get(&id).copied()
    }
}

/// How many Display members one task of [`DisplayMembers::of`] files.
const FILED_RUN: usize = 512;

/// The objects and the effects among `run`'s Display members, in its order.
fn file_run(
    frame: &PresentationFrame,
    sim: &Simulation,
    particles: &LookupMap<u64, DisplayParticlePlace>,
    run: &[DrawSlot],
) -> (ObjectRun, Vec<EffectMember>) {
    let mut objects = ObjectRun {
        members: Vec::with_capacity(run.len()),
        top: f32::INFINITY,
        bottom: f32::NEG_INFINITY,
    };
    let mut effects = Vec::new();
    // Every object store shares one id namespace
    // (`Simulation::allocate_stable_id`), so an id has one store and the
    // order of these tests picks no winner: records, Anims and Terrain
    // objects, the many, are asked first.
    for (layer, id) in run.iter().filter_map(DrawSlot::member) {
        let object = |kind| ObjectMember { layer, id, kind };
        let kind = if let Some((slot, span)) = frame.slot_and_span(id) {
            let slot = u32::try_from(slot).expect("a record slot fits the frame index");
            objects.push(object(ObjectKind::Record { slot, span }));
            continue;
        } else if let Some(anim) = sim.anim(id) {
            EffectKind::Anim(anim_screen_point(frame, anim, id))
        } else if sim.terrain_objects().objects().contains_key(&id) {
            continue;
        } else if sim.projectiles().get(id).is_some() {
            objects.push(object(ObjectKind::Bullet));
            continue;
        } else if sim.voxel_anims().get(id).is_some() {
            objects.push(object(ObjectKind::Debris));
            continue;
        } else if let Some(light) = frame.scene.spotlights.get(&id) {
            let [x, y, z] = light.coord;
            EffectKind::Spotlight(screen_point(x, y, z))
        } else if let Some(system) = sim.particle_systems().get(id) {
            let at = system.coords();
            EffectKind::ParticleSystem((!system.in_limbo()).then(|| screen_point(at.x, at.y, at.z)))
        } else if let Some(&place) = particles.get(&id) {
            let point =
                sim.particle_systems()
                    .display_particle_at(id, place)
                    .map(|(_, particle)| {
                        let at = particle.coords();
                        screen_point(at.x, at.y, at.z)
                    });
            EffectKind::Particle(place, point)
        } else {
            continue;
        };
        effects.push(EffectMember { id, kind });
    }
    (objects, effects)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "display_members_tests.rs"]
mod tests;
