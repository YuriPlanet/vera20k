//! EBolt4C2830 reverse tactical traversal and4C29E0 scene cleanup. These
//! copied effects have no Abstract ID or save record. Only FireAt's bolt
//! links to its source ([`ElectricBolts::follow_owners`]): stock only a Unit,
//! Phobos any Techno the weapon's `Bolt.FollowFLH` admits. Unlike lasers
//! they age on each tactical composite, even without Logic; a draw between
//! composites shows the last one's lines ([`ElectricBolts::shown`]).

use crate::app::match_runtime::sim_host::SimHost;
use crate::render::electric_bolt::{ElectricBoltDraw, ElectricBoltPalette};
use crate::render::surface_line::{SurfaceLine, SurfaceLineViewport};
use crate::sim::combat::electric_bolt::{ElectricBoltBirth, owner_source};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::MainRngDraws;

struct Bolt {
    birth: ElectricBoltBirth,
    owner_source: Option<ProjectileCoord>,
    phase: i32,
    decay: i32,
}

#[derive(Debug, serde::Serialize)]
pub struct ElectricBoltObservation {
    birth_frame: i32,
    from: [i32; 3],
    to: [i32; 3],
    z_adjust: i32,
    alternate_color: bool,
    phase: i32,
    decay: i32,
}

#[derive(Default)]
pub struct ElectricBolts {
    live: Vec<Bolt>,
    lines: Vec<SurfaceLine>,
    /// The camera `lines` are projected through.
    camera: [i32; 2],
}

impl ElectricBolts {
    pub fn create(&mut self, mut birth: ElectricBoltBirth) {
        // SpawnElectricBoltEffect (`0x006FD5F2..0x006FD606`) links a bolt
        // only into an empty Unit `+0x6DC`; the slot holds the Unit's live
        // owned bolt until that bolt's last pass (`0x004C29A9`). Phobos's
        // `_SetOwner` (`0x6FD5D6`) tracks a TechnoExt list instead, so
        // `one_owner_per_techno` is false there.
        if birth.one_owner_per_techno
            && let Some(owner) = birth.owner
            && self
                .live
                .iter()
                .any(|bolt| bolt.birth.owner.is_some_and(|held| held.unit == owner.unit))
        {
            birth.owner = None;
        }
        self.live.push(Bolt {
            phase: birth.phase,
            owner_source: birth.owner.map(|_| birth.from),
            decay: birth.lifetime,
            birth,
        });
    }

    /// Publish the active bolts' muzzle positions before lending the world.
    /// Draws beside that tick use the same coordinates until it comes back.
    pub fn capture_owner_sources(&mut self, host: &SimHost) {
        let Some(runtime) = host.home_runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        for bolt in &mut self.live {
            if let Some(owner) = bolt.birth.owner {
                bolt.owner_source = owner_source(
                    sim.entities(),
                    sim.interner(),
                    sim.terrain_objects(),
                    sim.resolved_terrain(),
                    sim.session().binary_frame(),
                    &runtime.resources.rules,
                    owner,
                );
            }
        }
    }

    /// `EBoltMgr::UpdateAndDrawAll @ 0x004C2830`'s owner arm before drawing: an owned bolt's
    /// source becomes its owner's current FLH, unless that answers the static
    /// zero coordinate (`0x008A0E50`). When the Unit is gone, its destructor's
    /// ClearOwner (`0x00735789`) leaves the bolt at its last source.
    pub(crate) fn follow_owners(&mut self, host: &SimHost) {
        self.capture_owner_sources(host);
        for bolt in self.live.iter_mut().rev() {
            if bolt.birth.owner.is_none() {
                continue;
            }
            match bolt.owner_source {
                Some(source) if source != ProjectileCoord::new(0, 0, 0) => {
                    bolt.birth.from = source;
                }
                Some(_) => {}
                None => bolt.birth.owner = None,
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// Manager4C2830 never uses elapsed time. A rejected clip still increments
    /// phase and shifts lifetime; a zero entry skips projection and increment.
    /// Geometry alone borrows Main. Upload/chunk replay only reads its output.
    pub(crate) fn composite(
        &mut self,
        viewport: SurfaceLineViewport,
        palette: Option<ElectricBoltPalette>,
        main: &mut MainRngDraws,
        mut visible: impl FnMut(&ElectricBoltBirth) -> bool,
    ) -> &[SurfaceLine] {
        self.lines.clear();
        self.camera = viewport.camera;
        // `viewport.camera` is the battlefield top-left corner, so bolt
        // projection is client-relative; clip against `[0, 0, w, h]` here and
        // let the shared line rasterizer apply the docked frame offset once.
        let client_viewport = SurfaceLineViewport {
            clip: [0, 0, viewport.clip[2], viewport.clip[3]],
            ..viewport
        };
        for bolt in self.live.iter_mut().rev() {
            if bolt.decay != 0 {
                let draw = ElectricBoltDraw {
                    from: bolt.birth.from,
                    to: bolt.birth.to,
                    z_adjust: bolt.birth.z_adjust,
                    phase: bolt.phase,
                    alternate_color: bolt.birth.alternate_color,
                    colors: bolt.birth.colors,
                    disable: bolt.birth.disable,
                    arcs: bolt.birth.arcs,
                };
                // EBoltMgr::UpdateAndDrawAll @ 0x004C2830 calls Draw4C1F20
                // before incrementing phase at4C293D, then shifts decay at
                //4C2942. Conceal only emitted pixels: the optional fog style
                // must not skip geometry's shared Main draws or either update.
                let emit = visible(&bolt.birth);
                draw.lines(
                    client_viewport,
                    palette.expect("loaded tactical PALETTE.PAL"),
                    main,
                    |line| {
                        if emit {
                            self.lines.push(line);
                        }
                    },
                );
                bolt.phase = bolt.phase.wrapping_add(1);
            }
            bolt.decay >>= 1;
        }
        self.live.retain(|bolt| bolt.decay != 0);
        &self.lines
    }

    /// The last composite's lines under the current camera.
    pub(crate) fn shown(&mut self, camera: [i32; 2]) -> &[SurfaceLine] {
        if camera != self.camera {
            for line in &mut self.lines {
                line.follow_camera(self.camera, camera);
            }
            self.camera = camera;
        }
        &self.lines
    }

    pub fn observations(&self) -> impl Iterator<Item = ElectricBoltObservation> + '_ {
        self.live.iter().map(|bolt| ElectricBoltObservation {
            birth_frame: bolt.birth.frame,
            from: [bolt.birth.from.x, bolt.birth.from.y, bolt.birth.from.z],
            to: [bolt.birth.to.x, bolt.birth.to.y, bolt.birth.to.z],
            z_adjust: bolt.birth.z_adjust,
            alternate_color: bolt.birth.alternate_color,
            phase: bolt.phase,
            decay: bolt.decay,
        })
    }

    /// Scenario53493F clears the entire nonserialized vector. Source death
    /// alone does not detach an ordinary6FD460 bolt (its owner link is null).
    pub(crate) fn clear_on_load(&mut self) {
        self.live.clear();
        self.lines.clear();
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "electric_bolt_lifetime_tests.rs"]
mod tests;
